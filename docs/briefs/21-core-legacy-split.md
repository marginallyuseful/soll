# Brief: Split core pipeline from legacy resolution mechanisms

## Problem Statement

The current pipeline hardcodes all resolution complexity into a single path: workspace resolution, tsconfig path aliases, barrel file handling, star exports, star imports, and extension probing all run unconditionally for every graph build. This creates two problems:

1. **Performance overhead for well-structured repos.** A codebase that uses only root-relative specifiers, has no barrels, no star exports/imports, and no tsconfig path overrides still pays the cost of workspace topology discovery, tsconfig parsing, barrel chain resolution, and workspace specifier matching. The pipeline cannot distinguish "this repo needs none of that" from "this repo needs all of it".

2. **Complexity ceiling.** Adding new legacy provisions (e.g., CommonJS `require()`, `module.exports`, path aliases beyond tsconfig) means adding more unconditional logic to the same pipeline. Each new mechanism interacts with every other mechanism, making the pipeline harder to reason about, test, and optimise. There is no way for a user to say "my repo doesn't use workspaces" and have the pipeline skip that work entirely.

The goal is to split the pipeline into a **core** that handles only ideal, modern TypeScript sources, and a set of **opt-in legacy provisions** that extend core when a repo needs them. Core should be as tight as possible in complexity and workload. Legacy provisions are individually enabled via configuration.

## What "ideal" means (core assumptions)

A source file is "ideal" when it uses only patterns that are unambiguous, cheap to resolve, and don't require cross-package or config-driven context:

| Pattern | Core (ideal) | Legacy provision |
|---------|:---:|:---:|
| Root-relative, fully-specified (`./src/foo.ts`) | Yes | — |
| File-relative specifiers (`./foo.ts` from `src/bar.ts`) | — | `file-relative` |
| Extension probing (`.ts`, `.tsx`, `/index.ts`) | — | `extension-probing` |
| Static `import { X } from './foo'` | Yes | — |
| Static `export { X }` / `export default` | Yes | — |
| Re-export named (`export { X } from './foo'`) | Yes | — |
| Bare package specifiers (`lodash`, `@scope/pkg`) | External (no edge) | `package-manager` / `workspaces` |
| `workspace:*` / `workspace:^` protocols | — | `workspaces` |
| `package.json` `exports` field resolution | — | `workspaces` |
| Lockfile dependency index (installed vs unknown) | — | `package-manager` |
| tsconfig `paths` / `baseUrl` aliases | — | `tsconfig-paths` |
| Barrel files (index.ts with only re-exports) | — | `barrels` |
| `export * from './foo'` (star re-exports) | — | `star-exports` |
| `import * as X from './foo'` (namespace imports) | — | `star-imports` |
| `jest.mock('./path')` | — | fact collector: `jest-mock` |
| `require('./path')` | — | fact collector: `dynamic-require` |
| `React.lazy(() => import('./path'))` | — | fact collector: `react-lazy` |

### Core-only pipeline

When no provisions are enabled, the pipeline:

1. **Discovery** — `git ls-files` / `git status` (unchanged)
2. **Fact extraction** — parse each file, extract imports and exports only (no full AST retention)
3. **Specifier resolution** — exact match only (specifier must resolve to a known file path as-is, no probing)
4. **Graph construction** — file nodes + resolved edges
5. **Affected-set** — standard transitive closure

Core expects fully-specified **root-relative** imports: `import { X } from './src/foo.ts'` (relative to the repo root, not the importing file). Even a file at `src/bar.ts` importing a sibling uses `'./src/foo.ts'`, not `'./foo.ts'`. This eliminates directory-relative resolution entirely — the specifier *is* the root-relative path. The `ExactMatchReducer` does a single file-set lookup with no path arithmetic.

**Implication: core fact extraction is path-agnostic.** Since specifiers are root-relative and self-contained, the core pipeline doesn't need to know the importing file's path to resolve them. `FileFact` in core mode only needs the file's content (for parsing) and content hash (for caching). The file's `RootRelativePath` is stored for graph node identity but is not consulted during core specifier resolution. Non-core reducers and collectors that need the file path (e.g., `FileRelativeReducer` for directory-relative resolution, `TsconfigPathsReducer` for per-directory tsconfig lookup) receive it via their context — but core extraction itself is path-free. This is a meaningful simplification: fact extraction can be parallelised without any file-path-dependent state.

**Implication: the interner becomes a non-core concern.** In the core pipeline, specifiers are opaque strings that are looked up verbatim in the file set — no interning is needed for resolution. `FileId` and `SymbolId` interning is still needed for graph node identity and edge symbol tracking, but the interner itself doesn't need to participate in core fact extraction. This means interning can be pushed out to the reducer phase: a `FileRelativeReducer` or `ExtensionProbeReducer` that transforms specifiers (stripping `./`, joining paths, probing extensions) needs the interner to intern resolved paths into `FileId`s. But core extraction can work with raw string specifiers and defer interning to the graph construction phase. This further decouples fact extraction from shared mutable state, improving parallelism.

Extensionless specifiers like `'./src/foo'` that require probing `.ts`/`.tsx`/`/index.ts` are unresolved in core — the `extension-probing` provision adds `ExtensionProbeReducer` for that. File-relative specifiers (where `'./foo.ts'` from `src/bar.ts` means `src/foo.ts`) also require a provision — they need the importing file's directory context to resolve. Bare specifiers resolve as `External` (no graph edge). Star exports/imports are parsed but not expanded — they create file-level edges (conservative fallback). Barrel detection and classification are skipped. tsconfig paths are not consulted.

### What "no full AST retention" means

Today, `parse_typescript` produces a `ParsedFile` containing imports, exports, and dynamic imports. The AST itself (tree-sitter tree or future oxc `Program`) is dropped after extraction. This is already the default.

The change: fact collectors that need the AST must be explicitly enabled, and they **declare** what level of parse they require. This opens the door to a future optimisation where core uses a faster partial parse (imports/exports only) when no collector requests the full AST.

#### Collector AST requirements — the request paradigm

Each collector declares what it needs from the parser via an `AstRequirement` enum:

```rust
/// What level of AST access a collector requires.
///
/// The pipeline inspects all registered collectors' requirements and
/// selects the maximum parse level needed. If no collector requires
/// the full AST, a future optimisation can use a partial parse that
/// only extracts imports and exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AstRequirement {
    /// No AST needed — collector works from ParsedFile (imports/exports) only.
    None,
    /// Full AST required — collector walks the oxc Program tree.
    FullAst,
}
```

The `FactCollector` trait gains:

```rust
pub trait FactCollector: std::fmt::Debug + Send + Sync {
    fn name(&self) -> &str;
    fn languages(&self) -> &[Language];
    /// Declare what parse level this collector needs.
    fn ast_requirement(&self) -> AstRequirement;
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput;
}
```

The registry computes the maximum requirement across all registered collectors:

```rust
impl FactCollectorRegistry {
    /// The highest AST requirement across all registered collectors.
    /// If empty or all collectors return None, the pipeline can skip the full parse.
    pub fn max_ast_requirement(&self) -> AstRequirement {
        self.collectors.iter()
            .map(|c| c.ast_requirement())
            .max()
            .unwrap_or(AstRequirement::None)
    }
}
```

**Current built-in collectors all require `FullAst`** — they walk `CallExpression` / `ImportExpression` nodes. This doesn't change any runtime behaviour today. The value is architectural: the pipeline knows *whether* it needs the full AST, and a future partial-parse optimisation can check `registry.max_ast_requirement() == AstRequirement::None` to skip the full oxc parse entirely.

#### How collectors access the AST and contribute to cache

Today's `extract_file_fact()` flow is: parse → extract imports/exports → run collectors → drop AST → return `FileFact`. The AST never outlives extraction. This stays the same — the split doesn't change *when* the AST lives, it changes *whether collectors run at all*.

**When no collectors are enabled (core-only):**

```
parse_typescript(content)
  → check registry.max_ast_requirement()
  → if None: future fast path (partial parse, imports/exports only)
  → if FullAst: oxc parse → Program AST (current path)
  → extract imports, exports, dynamic imports    ← core
  → drop AST (no collectors to run)
  → ParsedFile { imports, exports, dynamic_imports }
  → FileFact { parsed, content_hash, ... }
```

No collector code runs. No AST retention beyond core extraction. `CollectorOutput` is empty. This is the fastest path. Today both paths produce a full AST, but the `AstRequirement::None` branch is the hook for a future partial-parse optimisation.

**When collectors are enabled (any requires FullAst):**

```
parse_typescript(content)
  → oxc parse → Program AST (full)
  → extract imports, exports, dynamic imports    ← core
  → run all enabled collectors in parallel (shared &Program, &CollectorContext):
      collector.collect(&CollectorContext { program, source, imports, ... })
      → Vec<CollectorOutput { dynamic_imports, annotations }>
  → merge: core dynamic_imports ++ all collector dynamic_imports
  → drop AST
  → FileFact { parsed, content_hash, annotations, ... }
```

Collectors receive a `&CollectorContext` containing a borrowed reference to the AST (`&Program`). The pipeline holds the AST alive for the duration of the collector phase. Collectors are independent (they don't see each other's output) and the `CollectorContext` is shared and immutable, so they run in parallel via `rayon::join` or scoped threads. The merge step is sequential but trivial (concatenate vecs, merge annotation bags).

**Cache participation:**

The `CachedFileFact` stores everything needed to skip re-parsing on cache hit. Today it stores `imports`, `exports`, `dynamic_imports`. With this split, it additionally stores the collector annotations (see section 2a below). The cache key includes a fingerprint of the active collector set — so enabling `jest-mock` invalidates file caches because the stored fact may be missing jest-mock annotations.

```rust
/// Cache key components for a single file:
/// 1. path (workspace-relative)
/// 2. content_hash (xxHash3-64 of file bytes)
/// 3. collector_fingerprint (hash of sorted active collector names)
///
/// If any component changes, the cached fact is stale.
```

This means: switching from core-only to `jest-mock = true` causes a full re-parse (all file caches miss on collector fingerprint). But subsequent runs with the same collector set hit normally.

## Design

### 1. Configuration via `filescope.toml`

Introduce a project-level configuration file at the repository root:

```toml
# filescope.toml

# Provisions extend core with legacy pattern support.
# Each provision is off by default — core assumes ideal sources.
[provisions]
file-relative = true       # resolve specifiers relative to importing file's directory
extension-probing = true   # probe .ts/.tsx/.d.ts/index.ts for extensionless specifiers
package-manager = true     # parse lockfiles to distinguish installed deps from unknown specifiers
workspaces = true          # bare specifiers, workspace protocols, pkg exports
tsconfig-paths = true      # tsconfig paths/baseUrl alias resolution
barrels = true             # barrel file detection + symbol-aware propagation
star-exports = true        # expand export * chains to symbol-level edges
star-imports = true        # resolve import * namespace bindings

# Fact collectors extract additional facts from the AST.
# Each collector is off by default — core only extracts imports/exports.
[collectors]
jest-mock = true           # jest.mock('./path') → dependency edges
dynamic-require = true     # require('./path') → dependency edges
react-lazy = true          # React.lazy(() => import('./path')) → dependency edges
```

**Semantics:**

- Missing `filescope.toml` = all provisions and collectors disabled (pure core)
- Missing key = that provision/collector disabled
- `true` = enabled, `false` = explicitly disabled (same as missing)
- Unknown keys = hard error (catches typos)

**Discovery:** The CLI and napi entry points look for `filescope.toml` at the git root. The file is optional. Config is parsed once at startup and threaded through the pipeline as an immutable `FilescopeConfig` struct.

### 2. Pipeline composition from config

The pipeline is currently hardcoded in `FactsPipelineBuilder::build()`:

```rust
// Current (hardcoded)
let pipeline = Pipeline::new()
    .add_specifier_reducer(ExtensionProbeReducer::new())
    .add_specifier_reducer(WorkspaceReducer::new())
    .add_enrichment_reducer(BarrelClassifierReducer::new());
```

After the split, composition is config-driven:

```rust
/// Compose the reducer pipeline from configuration.
///
/// Core reducers (ExtensionProbeReducer) always run.
/// Legacy provisions are added only when enabled in config.
pub fn compose_pipeline(config: &FilescopeConfig) -> Pipeline {
    let mut pipeline = Pipeline::new()
        .add_specifier_reducer(ExactMatchReducer::new());

    if config.provisions.file_relative {
        pipeline = pipeline.add_specifier_reducer(FileRelativeReducer::new());
    }

    if config.provisions.extension_probing {
        pipeline = pipeline.add_specifier_reducer(ExtensionProbeReducer::new());
    }

    if config.provisions.package_manager {
        pipeline = pipeline.add_specifier_reducer(PackageManagerReducer::new());
    }

    if config.provisions.workspaces {
        pipeline = pipeline.add_specifier_reducer(WorkspaceReducer::new());
    }

    if config.provisions.tsconfig_paths {
        pipeline = pipeline.add_specifier_reducer(TsconfigPathsReducer::new());
    }

    if config.provisions.barrels {
        pipeline = pipeline.add_enrichment_reducer(BarrelClassifierReducer::new());
    }

    // star-exports and star-imports affect edge creation strategy
    // in the specifier resolution phase, not as separate reducers

    pipeline
}
```

Similarly, collector composition:

```rust
pub fn compose_collectors(config: &FilescopeConfig) -> FactCollectorRegistry {
    let mut registry = FactCollectorRegistry::new();

    if config.collectors.jest_mock {
        registry.add(JestMockCollector::new());
    }
    if config.collectors.dynamic_require {
        registry.add(DynamicRequireCollector::new());
    }
    if config.collectors.react_lazy {
        registry.add(ReactLazyCollector::new());
    }

    registry
}
```

### 2a. Extensible fact model — annotations instead of fixed fields

Today, `CollectorOutput` has fixed fields (`dynamic_imports: Vec<DynamicImportRecord>`, `test_cases: Vec<TestCaseRecord>`). Adding a new collector that produces a new kind of fact requires changing `CollectorOutput`, `ParsedFile`, `CachedFileFact`, `CachedFileFact` serialization, and every consumer that merges outputs. This doesn't scale.

**Design: typed annotation bag.**

Collectors and enrichment reducers contribute **annotations** — typed key-value entries keyed by a string name, with serializable values. The core data model (`FileFact`, `FileNode`) carries an opaque annotation map rather than fixed fields for each concern.

```rust
/// A typed, serializable annotation contributed by a collector or reducer.
///
/// Each annotation is keyed by a collector/reducer name (e.g., "jest-mock")
/// and contains a serializable value. The core pipeline does not interpret
/// annotations — it stores, caches, and forwards them. Consumers query
/// annotations by key and deserialize to their expected type.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Annotation {
    /// Collector or reducer name that produced this annotation.
    pub key: String,
    /// Serialized value (postcard bytes).
    pub value: Vec<u8>,
}

/// Bag of annotations attached to a file fact or graph node.
///
/// Annotations are opaque to the core pipeline. Collectors produce them,
/// the cache persists them, and consumers query them by key.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Annotations {
    entries: Vec<Annotation>,
}

impl Annotations {
    /// Insert or replace an annotation by key.
    pub fn set<T: Serialize>(&mut self, key: &str, value: &T) { ... }

    /// Query an annotation by key, deserializing to the expected type.
    /// Returns None if the key is absent.
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> { ... }

    /// Check if an annotation exists.
    pub fn has(&self, key: &str) -> bool { ... }
}
```

**Annotations live at three levels:** file facts (produced by collectors), graph nodes (produced by enrichment reducers), and graph edges (produced by specifier reducers and enrichment reducers). Each level carries its own `Annotations` bag.

#### Fact annotations (file-level, from collectors)

Collectors produce per-file annotations during the extraction phase. These are cached alongside the `CachedFileFact` and restored on cache hits.

| Collector | Annotation key | Value type | Example |
|-----------|---------------|------------|---------|
| `JestMockCollector` | `"jest-mock"` | `Vec<DynamicImportRecord>` | `jest.mock('./foo')` edges |
| `DynamicRequireCollector` | `"dynamic-require"` | `Vec<DynamicImportRecord>` | `require('./bar')` edges |
| `ReactLazyCollector` | `"react-lazy"` | `Vec<DynamicImportRecord>` | `import()` in lazy callbacks |

**`CollectorOutput` becomes:**

```rust
/// Output from a single collector invocation.
///
/// Contains additional dependency edges (resolved alongside core imports)
/// and arbitrary annotations (opaque to core, consumed by downstream).
#[derive(Debug, Default)]
pub struct CollectorOutput {
    /// Additional dependency edges discovered by this collector.
    /// These are merged with core dynamic_imports before specifier resolution.
    pub dynamic_imports: Vec<DynamicImportRecord>,
    /// Typed annotations keyed by collector name.
    /// Persisted in cache, forwarded to consumers.
    pub annotations: Annotations,
}
```

`dynamic_imports` stays as a first-class field because the pipeline needs to resolve them as edges — they're not opaque data. Everything else goes through annotations.

#### Node annotations (graph-level, from enrichment reducers)

Enrichment reducers annotate `FileNode`s after the graph structure is built. `FileNode` carries an `Annotations` bag:

```rust
pub struct FileNode {
    pub file_id: FileId,
    pub path: RootRelativePath,
    pub annotations: Annotations,
}
```

No more `is_barrel` field. Consumers query `node.annotations.get::<BarrelInfo>("barrel")` directly.

| Reducer | Annotation key | Value type | Purpose |
|---------|---------------|------------|---------|
| `BarrelClassifierReducer` | `"barrel"` | `BarrelInfo { has_star_export }` | Barrel file metadata |

#### Edge annotations (graph-level, from specifier + enrichment reducers)

This is the key new concept. `FileEdge` carries an `Annotations` bag alongside its existing fields:

```rust
pub struct FileEdge {
    pub from: FileId,
    pub to: FileId,
    pub kind: EdgeKind,
    pub is_type_only: bool,
    pub annotations: Annotations,
}
```

**Core always produces a `"symbols"` edge annotation** tracking which symbol names flow through the edge. This replaces the current `symbols: Vec<SymbolId>` field with an annotation that any reducer can read and enrich:

```rust
/// Symbols flowing through an import/export edge.
///
/// Core populates this from static import/export records.
/// Enrichment reducers (barrel, star-export) can refine it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolFlow {
    /// Named symbols imported/exported through this edge.
    /// Empty means file-level edge (all symbols, unknown granularity).
    pub names: Vec<SymbolId>,
    /// Whether this is a wildcard edge (export *, import *).
    /// Wildcard edges carry no named symbols — all symbols flow through.
    pub is_wildcard: bool,
}
```

**How barrel handling builds on edge annotations:**

Without the `barrels` provision, core creates edges with `SymbolFlow` from static analysis:
- `import { Foo } from './bar'` → edge with `names: [Foo], is_wildcard: false`
- `export * from './utils'` → edge with `names: [], is_wildcard: true`
- `import * as X from './foo'` → edge with `names: [], is_wildcard: true`

With `barrels` + `star-exports` enabled, the `BarrelClassifierReducer` enriches edges through barrel files:

1. Identifies barrel nodes (files with only re-export statements)
2. For non-wildcard re-exports through a barrel, the edge's `SymbolFlow.names` already lists the symbols — no change needed
3. For wildcard re-exports (`export * from`), traces the re-export chain to resolve symbol origins and replaces the wildcard edge with concrete `SymbolFlow.names` where possible
4. Affected-set computation reads edge `SymbolFlow` annotations to filter propagation: when walking through a barrel, only propagate to consumers whose edge symbols overlap with the changed file's contributed symbols

This means barrel-aware affected propagation is just a consumer of the general `SymbolFlow` edge annotation — not a special case in the affected-set algorithm. Any future reducer that refines symbol flow (e.g., tree-shaking analysis) works the same way.

**Reducers can also add custom edge annotations** beyond `SymbolFlow`:

```rust
// Example: a future "usage-site" reducer annotating edges with line numbers
edge.annotations.set("usage-sites", &vec![Span { start: 42, end: 58 }]);
```

#### Cache integration

`CachedFileFact` gains an `annotations: Vec<CachedAnnotation>` field where `CachedAnnotation` is `{ key: String, value: Vec<u8> }`. The annotation bytes are already serialized (postcard), so caching is zero-copy — just store/restore the byte blob. No deserialization needed unless a consumer queries a specific key.

Node and edge annotations are part of the graph-level cache, not the per-file cache. They're rebuilt when the graph is rebuilt (controlled by the config content hash in the graph cache key).

**Adding a new collector or reducer never requires changing:**
- `FileFact` struct
- `ParsedFile` struct
- `CachedFileFact` struct
- `FileNode` struct
- `FileEdge` struct
- Any serialization code

You implement the trait, contribute annotations at the appropriate level (fact/node/edge), and consumers query by key.

### 3. `PackageManagerReducer` (new specifier reducer)

Parses the project's lockfile to build an index of installed dependencies. This enables the pipeline to distinguish bare specifiers that are installed packages from those that are typos or missing dependencies.

**Supported lockfiles:**

| Package manager | Lockfile | Notes |
|----------------|----------|-------|
| npm | `package-lock.json` | v2/v3 format, `packages` map |
| pnpm | `pnpm-lock.yaml` | v6/v9 format, `packages` map |
| yarn 1 (classic) | `yarn.lock` | flat dependency list |
| yarn 2+ (berry) | `yarn.lock` | structured format, different from v1 |
| bun | `bun.lockb` | binary format (needs `bun` to convert to text) |

**Behaviour:**

- Runs after `ExactMatchReducer` and `ExtensionProbeReducer` (if enabled), before `WorkspaceReducer`
- Only processes bare specifiers (non-relative)
- Looks up the package name in the lockfile dependency index
- If found: resolves as `External { package_name, version }` — no graph edge, but the specifier is validated as a real dependency
- If not found and `workspaces` provision is also disabled: emits a diagnostic (`UNKNOWN_SPECIFIER`) — the specifier matches neither an installed package nor a workspace package
- If not found and `workspaces` provision is enabled: passes to `WorkspaceReducer` (it might be a workspace package)

**Lockfile discovery:** Auto-detected from the git root. Looks for lockfiles in priority order (npm → pnpm → yarn → bun). If multiple exist, uses the one matching the detected package manager (presence of `.npmrc`, `pnpm-workspace.yaml`, `.yarnrc.yml`, `bunfig.toml`).

**Cache invalidation:** The lockfile content hash participates in the graph cache key. When dependencies change (lockfile modified), the graph is rebuilt. Individual file caches remain valid — only the graph-level external dependency index is rebuilt.

**Edge metadata:** When `package-manager` is enabled, `External` edges gain a version annotation:

```rust
/// Metadata for an external (non-local) dependency edge.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalDependency {
    pub package_name: String,
    pub version: String,
}
```

This is stored as an edge annotation (`"external-dep"`) on `External` edges. Consumers (e.g., security scanners, license checkers) can query it.

### 4. `TsconfigPathsReducer` (new specifier reducer)

tsconfig path resolution exists in the resolver crate (`TsconfigStore`) but is **not wired into the reducer pipeline**. This brief promotes it to a proper specifier reducer:

- Runs after `PackageManagerReducer` (if enabled)
- Matches bare specifiers against tsconfig `paths` patterns
- Resolves via `baseUrl` + pattern substitution + extension probing
- Only added to the pipeline when `provisions.tsconfig-paths = true`

### 5. Star export/import handling strategy

**When `star-exports = false` (core default):**
- `export * from './foo'` is parsed and creates a **file-level edge** (conservative)
- No barrel chain resolution, no symbol-origin tracing
- Affected-set propagates through the file-level edge normally

**When `star-exports = true`:**
- `export * from './foo'` triggers barrel chain resolution
- Symbol origins are traced through re-export chains
- Symbol-aware affected propagation through barrels (existing design from brief-20)

**When `star-imports = false` (core default):**
- `import * as X from './foo'` creates a file-level edge (all symbols)
- No namespace binding resolution

**When `star-imports = true`:**
- Namespace import symbols are resolved to their individual exports
- Enables symbol-level affected filtering for namespace consumers

### 6. `FilescopeConfig` type

```rust
/// Project-level configuration parsed from filescope.toml.
///
/// Controls which provisions and collectors are active for this repository.
/// Missing file or missing keys default to disabled (pure core pipeline).
#[derive(Debug, Clone, Default)]
pub struct FilescopeConfig {
    pub provisions: Provisions,
    pub collectors: Collectors,
}

#[derive(Debug, Clone, Default)]
pub struct Provisions {
    pub file_relative: bool,
    pub extension_probing: bool,
    pub package_manager: bool,
    pub workspaces: bool,
    pub tsconfig_paths: bool,
    pub barrels: bool,
    pub star_exports: bool,
    pub star_imports: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Collectors {
    pub jest_mock: bool,
    pub dynamic_require: bool,
    pub react_lazy: bool,
}
```

Lives in `crates/core/` since it's consumed by multiple crates (graph pipeline, facts pipeline, CLI, napi).

### 7. Cache invalidation

The `filescope.toml` content hash is included in the graph cache key. When provisions change (e.g., enabling `barrels`), the entire graph is rebuilt. This is correct because the same source files produce different graph structures depending on which provisions are active.

Individual file caches (parsed imports/exports) remain valid across config changes — only the graph-level cache is invalidated. Collector outputs are keyed by the set of active collectors, so enabling a new collector invalidates only collector caches.

### 8. CLI surface

```bash
# Show active config
filescope config

# Override provisions via CLI flags (useful for CI, debugging)
filescope affected --base main --provision workspaces --provision barrels
filescope affected --base main --collector jest-mock

# Disable all provisions (force core-only, even if filescope.toml enables them)
filescope affected --base main --core-only

# Analyse the codebase and suggest the matching configuration
filescope diagnose
```

CLI flags merge with (and override) `filescope.toml`. `--core-only` is a convenience flag that disables all provisions and collectors regardless of config file.

#### `filescope diagnose` — automatic configuration suggestion

Recommends the minimal `filescope.toml` by running the full pipeline with all provisions and collectors enabled, then observing which ones actually produced meaningful output. This is the primary onboarding path — no bespoke detection heuristics, just the existing reducer and collector logic telling you what your codebase needs.

**How it works:**

1. **Run the pipeline with everything enabled** — compose the pipeline with all provisions and all collectors active. Run the full graph build (discovery → fact extraction → specifier resolution → enrichment).

2. **Track reducer attribution** — during specifier resolution, the pipeline already tries reducers in order and the first non-Skip result wins. In diagnose mode, the pipeline additionally records *which reducer* resolved each specifier. This is a single `HashMap<reducer_name, count>` increment per specifier — negligible overhead.

    ```rust
    /// Attribution data collected during a diagnose run.
    pub struct PipelineAttribution {
        /// How many specifiers each reducer resolved.
        pub specifier_wins: HashMap<String, usize>,
        /// Example specifiers per reducer (capped at 3 for output).
        pub specifier_examples: HashMap<String, Vec<(String, String)>>, // (file, specifier)
    }
    ```

3. **Check collector output** — after fact extraction, check each collector's `CollectorOutput`. If `dynamic_imports` is non-empty or `annotations` is non-empty, that collector found patterns in the codebase and should be enabled.

4. **Check enrichment output** — after the enrichment phase, check if any nodes gained annotations. If `BarrelClassifierReducer` annotated any nodes as barrels, the `barrels` provision is useful.

5. **Derive recommendation** — a provision/collector is recommended if and only if the corresponding reducer/collector produced non-trivial output:

    | Component | "Produced output" means | Recommended provision/collector |
    |-----------|------------------------|-------------------------------|
    | `ExactMatchReducer` | resolved ≥1 specifier | (always on — core) |
    | `FileRelativeReducer` | resolved ≥1 specifier | `file-relative = true` |
    | `ExtensionProbeReducer` | resolved ≥1 specifier | `extension-probing = true` |
    | `PackageManagerReducer` | validated ≥1 bare specifier against lockfile | `package-manager = true` |
    | `WorkspaceReducer` | resolved ≥1 bare specifier to workspace package | `workspaces = true` |
    | `TsconfigPathsReducer` | resolved ≥1 specifier via tsconfig paths | `tsconfig-paths = true` |
    | `BarrelClassifierReducer` | annotated ≥1 node as barrel | `barrels = true` |
    | Star re-export edges exist | ≥1 `ReExportWildcard` edge in graph | `star-exports = true` |
    | Namespace import edges exist | ≥1 namespace import edge in graph | `star-imports = true` |
    | `JestMockCollector` | produced ≥1 dynamic import | `jest-mock = true` |
    | `DynamicRequireCollector` | produced ≥1 dynamic import | `dynamic-require = true` |
    | `ReactLazyCollector` | produced ≥1 dynamic import | `react-lazy = true` |

    This is the key insight: **no separate detection heuristics**. The reducers and collectors *are* the detection logic. If the reducer resolved something, the provision is needed. If it didn't, it isn't.

6. **Output** — the recommended `filescope.toml` content, with comments showing attribution counts and examples:

```toml
# Generated by `filescope diagnose`
# FileRelativeReducer resolved 1847 specifiers
#   e.g. src/utils/helpers.ts → ./format.ts
# ExtensionProbeReducer resolved 2089 specifiers
#   e.g. src/index.ts → ./utils (→ ./utils.ts)
# WorkspaceReducer resolved 234 specifiers
#   e.g. src/api/client.ts → @myorg/utils

[provisions]
file-relative = true
extension-probing = true
workspaces = true

# JestMockCollector found 47 dynamic imports
#   e.g. src/__tests__/api.test.ts → jest.mock('./client')

[collectors]
jest-mock = true
```

Only provisions and collectors that produced output are included. Everything else is omitted (not written as `false`).

7. **Optional `--write` flag** — writes the recommended config directly to `filescope.toml`:

```bash
# Preview what would be written (prints to stdout)
filescope diagnose

# Write the recommended config to filescope.toml
filescope diagnose --write
```

`--write` creates `filescope.toml` at the git root (or updates an existing one, preserving user-added comments and merging with existing overrides). Without `--write`, the TOML is printed to stdout for review.

**Why this design:**

- **No detection heuristic drift** — if a reducer's logic changes (e.g., ExtensionProbeReducer gains support for `.mts`), diagnose automatically reflects the new behaviour without any detection code changes.
- **Single pipeline run** — diagnose runs the same pipeline as a normal `filescope affected`, just with everything enabled and attribution tracking on. No separate scanning passes.
- **Testable** — the attribution tracking is a small addition to `Pipeline::execute`. Tests can assert that specific reducers win specific specifiers in fixture repos.
- **Zero maintenance for new provisions** — adding a new provision/collector to the pipeline automatically makes it discoverable by diagnose. The diagnose command just reads the attribution map and collector outputs.

### 9. Diagnostics for disabled provisions

When a provision is disabled but the pipeline encounters a pattern that would need it, emit an informational diagnostic:

```
info[PROVISION_DISABLED]: bare specifier 'lodash' requires 'workspaces' provision
  --> src/utils/helpers.ts:3:27
   |
 3 | import { debounce } from 'lodash';
   |                           ^^^^^^^^
   = help: add `workspaces = true` to [provisions] in filescope.toml
   = note: specifier resolved as external package (no graph edge)
```

#### Distinguishing workspace packages from external dependencies

The `lodash` example above is misleading — `lodash` is a third-party npm dependency, not a workspace package. Even with `workspaces = true`, it resolves as `External`. The diagnostic shouldn't suggest enabling `workspaces` for a package that will never be local.

**Core behaviour (no provisions):** All bare specifiers (non-relative) resolve as `External { package_name }`. No graph edge, no diagnostic. This is correct — core doesn't know the workspace topology, so it can't distinguish `lodash` from `@myorg/utils`.

**With `workspaces = true`:** The `WorkspaceReducer` has access to `WorkspaceTopology` and can distinguish:
- `@myorg/utils` → matches a workspace package → resolved to local source, graph edge created
- `lodash` → no match in workspace topology → `External { package_name }`, no edge

**Diagnostic strategy for bare specifiers in core-only mode:**

Don't emit `PROVISION_DISABLED` for every bare specifier — that would be noisy and mostly wrong. Instead, only emit diagnostics when there's evidence the specifier *might* be a workspace package:

1. **Scoped packages matching the repo's org** — if the repo contains `@myorg/foo` as a workspace package and core encounters `import from '@myorg/bar'`, that's likely a workspace package. But core doesn't know workspace topology (that's the whole point).

2. **Better approach: no diagnostic for bare specifiers in core mode.** Bare specifiers silently resolve as `External`. The `workspaces` provision is opt-in, and its absence is the user's explicit choice. The `filescope config` command shows what's enabled and what's not — that's the discovery path.

**The `package-manager` provision** fills this gap. Without it, core treats all bare specifiers as `External` with no further information. With it, the pipeline parses lockfiles to build a dependency index that distinguishes installed packages from unknown specifiers.

3. **Diagnostics for provisions only fire for patterns core *does* parse but *handles conservatively*:**

```
info[PROVISION_AVAILABLE]: star re-export creates file-level edge (symbol tracing disabled)
  --> src/index.ts:2:1
   |
 2 | export * from './utils';
   | ^^^^^^^^^^^^^^^^^^^^^^^^
   = help: enable `star-exports = true` in [provisions] for symbol-level tracing
   = note: file-level edge is conservative (no false negatives)

info[PROVISION_AVAILABLE]: barrel file detected but not classified
  --> src/components/index.ts
   = help: enable `barrels = true` in [provisions] for barrel-aware affected analysis
```

These are actionable — the user can see what they'd gain by enabling each provision. External dependencies never trigger diagnostics because there's nothing to gain.

This helps users understand why certain patterns are handled conservatively and guides them toward enabling the right provisions.

## Scope

### In scope
- `FilescopeConfig` type in `crates/core/`
- TOML parser for `filescope.toml` (use `toml` crate)
- `Annotations` bag type in `crates/core/` (used by facts, nodes, edges)
- `SymbolFlow` edge annotation type in `crates/core/`
- `ExactMatchReducer` (core specifier reducer — direct file-set lookup, no probing)
- `ExtensionProbeReducer` moved behind `extension-probing` provision
- `PackageManagerReducer` as a new specifier reducer — lockfile parsing for npm/pnpm/yarn 1/yarn 2+/bun
- Config-driven pipeline composition in `crates/graph/src/facts_pipeline.rs`
- Config-driven collector composition in `crates/facts/`
- `TsconfigPathsReducer` as a new specifier reducer in `crates/graph/src/reducer/builtins/`
- Star export/import behaviour gated on provision flags
- Replace `FileEdge::symbols` with `SymbolFlow` edge annotation
- Replace `FileNode::is_barrel` with node annotation
- Barrel-aware affected propagation reads `SymbolFlow` annotations
- `--provision`, `--collector`, `--core-only` CLI flags
- `filescope config` CLI command
- `filescope diagnose` CLI command (pattern detection, config suggestion, `--write`)
- Diagnostics for disabled-provision encounters
- Config content hash in graph cache key
- Thread `FilescopeConfig` through napi bindings
- Performance benchmarking of core-only vs full pipeline

### Out of scope
- New provisions beyond the ones listed (CommonJS, etc.)
- New fact collectors beyond the existing three
- User-defined fact collectors (WASM/dylib plugin system)
- Refactoring existing reducers to leverage core simplifications is **in scope** — e.g., `ExtensionProbeReducer` may inherit file-relative resolution concerns from `FileRelativeReducer`, or the `ExactMatchReducer` may absorb logic currently spread across multiple reducers. New reducers (`ExactMatchReducer`, `FileRelativeReducer`, `PackageManagerReducer`, `TsconfigPathsReducer`) are explicitly in scope. Existing reducers (`ExtensionProbeReducer`, `WorkspaceReducer`, `BarrelClassifierReducer`) may be refactored to work cleanly with the core/provision boundary.
- Migration tooling to help repos generate their initial `filescope.toml`
