# `package.json` as a Data-File Fact

> **Status:** Draft for review. Once approved, this becomes the input to the writing-plans skill.
>
> **Relationship to other work:** This is a precursor to `2026-05-30-forbidden-provisions-policy-design.md` (forbidden provisions + `soll check`). That work assumes `PackageJson` lives in `crates/core/` and is reachable as a fact; this spec delivers that prerequisite. The two specs are designed so this one ships cleanly on its own — every change here is a code-quality win independent of any future policy mechanism.

## Goal

Bring `package.json` into soll's existing **data-file fact collector** pipeline, alongside `bun_config`, `jest_config`, `vitest_config`, `vite_config`, `playwright_config`, and `tsconfig_dep`. After this work:

- One canonical `PackageJson` type lives in `crates/core/`, reachable by every crate that needs it.
- One collector — `PackageJsonCollector` — parses each in-scope `package.json` exactly once per content hash, persistently cached via `crates/store/`.
- Every existing ad-hoc parser is deleted. Consumers read from `FactsMap`.

This work has no user-visible behaviour change. It's a structural cleanup that fixes a pre-existing anomaly.

## Background

### The data-file collector pattern

Soll's structure is **discovery → parse → facts → reducers → graph**. The facts crate has a first-class mechanism for parsing structured config files:

- A collector declares a `data_file_filter` glob.
- The pipeline parses matching files to `serde_json::Value` (transient — lives only for the duration of one collector invocation) and hands them to the collector via `AstContext::Json { value }`.
- The collector returns typed annotations attached to the file's `FileFact`.
- `FileFact` is cached as `CachedFileFact` in the content-hash-keyed KV store (`crates/store/`), persistent across processes. **The cached payload is the typed annotation** (postcard-serialised); the `serde_json::Value` is never stored.
- On a subsequent run with unchanged file content, the pipeline does **not** parse the JSON — it deserialises the cached postcard blob directly to the typed annotation. The parse cost is paid exactly once per content hash, ever.
- Reducers read the typed annotation from `FactsMap`.

**Why route `package.json` through this rather than parsing fresh:** the win is the persistent cache and the deserialise-only fast path. In principle the parse is also shared across collectors that match the same file, but `**/package.json` has only one matcher (ours) so that benefit is theoretical here. The real win is the cache.

Collectors already using this pattern: `bun_config`, `jest_config`, `vitest_config`, `vite_config`, `playwright_config`, `tsconfig_dep`. All produce typed annotations from parsed JSON.

### The `package.json` anomaly

`package.json` predates the data-file collector mechanism. Three sites parse it ad-hoc, bypassing the facts pipeline entirely:

| Site | Field needed | Parse approach |
|---|---|---|
| `crates/resolver/src/package_json_discovery.rs` | `workspaces` | `vfs.read_to_string` + `serde_json::from_str`, then plucks the field |
| `crates/lockfile/src/composite.rs` | `peerDependencies` | same pattern, different field |
| `crates/graph/src/reducer/builtins/package_imports.rs` | full `PackageJson`, with a per-reducer `HashMap<PathBuf, Option<Arc<PackageJson>>>` in `ReducerCache` because no shared cache exists | works around the absence of a shared cache |

`PackageJson::from_path` in `crates/resolver/src/types.rs` is the closest thing to a canonical parser, but:
- It lives in the wrong crate (`resolver`, below which `lockfile` sits in the dep graph; `lockfile` can't reach it without a cycle).
- It reads from disk on every call.
- Unchanged manifests get re-parsed on every fresh `soll` invocation, despite `crates/store/` having a content-hash-keyed persistent KV that handles every other fact.

## Design

### `PackageJson` moves to `crates/core/`

New module `crates/core/src/package_json.rs`. Contents:

```rust
pub struct PackageJson {
    pub name:              Option<String>,
    pub main:              Option<String>,
    pub types:             Option<String>,
    pub exports:           Option<ExportsField>,
    pub imports:           Option<ExportsField>,
    pub dependencies:      HashMap<String, String>,
    pub dev_dependencies:  HashMap<String, String>,
    pub workspaces:        Option<Workspaces>,
    pub peer_dependencies: HashMap<String, String>,
}

pub enum Workspaces {
    Array(Vec<String>),                 // ["packages/*", "apps/*"]
    Object { packages: Vec<String> },   // Yarn's { "packages": [...] } shape
}

pub enum ExportsField { String(String), Map(HashMap<String, ExportsField>), Array(Vec<ExportsField>), Null }
```

`ExportsField` + `parse_exports_field` + `parse_string_map` move along with `PackageJson` unchanged. Every `use soll_resolver::types::PackageJson` becomes `use soll_core::package_json::PackageJson`.

**Why `crates/core/`:** `crates/facts/` (the collector's home) depends on `core` and not on `resolver`. `crates/lockfile/` also depends on `core` and not on `resolver`. Both need the type. `core` already holds shared types (`FileId`, `RootRelativePath`, `Annotations`, `Vfs`, `FileCategory`). Promotion to a dedicated `crates/package-json/` crate is deferred until the struct outgrows `core`.

### New fields, scoped to this work

Only fields with existing consumers in the codebase are added:

- `workspaces: Option<Workspaces>` — consumed by `package_json_discovery.rs`.
- `peer_dependencies: HashMap<String, String>` — consumed by `lockfile/composite.rs`.

Additional fields like `resolutions` / `overrides` / `pnpm_overrides` are explicitly **out of scope** for this work — they belong to the policy spec, which can add them to `PackageJson` without further unification work because the foundation lands here.

### Construction API

```rust
impl PackageJson {
    /// Parse from a pre-parsed JSON document. No I/O, no diagnostics.
    /// Missing or unrecognised fields produce `None` / empty defaults.
    pub fn from_json_value(value: &serde_json::Value) -> Self { ... }
}
```

That's the entire production constructor. The collector calls `from_json_value` because the facts pipeline already parsed the JSON. The lockfile composite hasher calls `from_json_value` because it parses `node_modules` manifests synchronously (see "Lockfile composite hasher" below).

`PackageJson::from_path(&Path, &dyn Vfs)` is **deleted**. No production caller needs the I/O+parse combination once consumers read from `FactsMap`.

### `PackageJsonCollector`

New collector under `crates/facts/src/custom/package_json.rs`, structured identically to `bun_config_collector` and friends:

```rust
pub const PACKAGE_JSON_KEY: AnnotationKey =
    AnnotationKey::new("package_json", TypeTag::PackageJson);

pub struct PackageJsonCollector {
    data_file_filter: FileFilter,
}

impl PackageJsonCollector {
    pub fn new() -> Self {
        Self {
            data_file_filter: FileFilter::Glob(vec!["**/package.json".to_owned()]),
        }
    }
}

impl FactCollector for PackageJsonCollector {
    fn data_file_filter(&self) -> Option<&FileFilter> { Some(&self.data_file_filter) }

    fn collect(&self, _ctx: &CollectorContext, ast: &AstContext<'_>, _: &mut DiagnosticBag) -> CollectorOutput {
        let value = match ast {
            AstContext::Json { value } => value,
            _ => return CollectorOutput::default(),
        };
        let pkg = PackageJson::from_json_value(value);
        let mut output = CollectorOutput::default();
        output.annotations.insert(PACKAGE_JSON_KEY, pkg.into_annotation());
        output
    }
}
```

`PACKAGE_JSON_KEY` + `TypeTag::PackageJson` register in the annotations registry in `crates/core/`, alongside existing tags (`TypeTag::BunConfig`, etc.).

Caching is automatic — `CollectorOutput` annotations are part of `FileFact` → `CachedFileFact` → KV store. The same content-hash → postcard blob → cross-process persistence that already works for every other data-file collector.

### Conditional registration

`PackageJsonCollector` is **not unconditionally registered**. It joins the default registry only when at least one active consumer needs `PackageJson`:

```rust
fn needs_package_json(config: &SollConfig) -> bool {
    config.resolve.workspaces.is_active()
        || config.resolve.package_manager.is_active()
        || config.resolve.package_imports.is_active()
}
```

`Provision::is_active()` is the runtime rollup of the current `bool`-typed provisions (`true` when enabled). If every consumer provision is disabled (e.g., `core_only`), the collector is not registered, the facts pipeline does not parse any `package.json`, and the per-manifest work is exactly zero.

The forbidden-provisions follow-up spec extends `needs_package_json` to include `package-overrides`. No changes here beyond the predicate's call site being a single function.

This matches the existing pattern for implicit collectors (e.g., the `tsconfig_dep` collector that lives under the `tsconfig-paths` provision).

### Consumers read from `FactsMap`

The `PackageJson` annotation lives on **the manifest file's own `FileFact`** — exactly one annotation per `package.json`, not duplicated onto importing source files. Consumers locate the relevant manifest by walking up the importer's directory chain and looking up `<ancestor>/package.json` in the path interner. Two cases:

- **`FileId` is interned for that path** — the manifest exists and is part of the workspace. `facts.get(file_id)` returns its `FileFact`; the typed annotation is extracted from there.
- **No `FileId` interned** — the manifest doesn't exist (the discovery layer would have interned it if it did). Walk continues up to the next ancestor.

The interner doubles as the negative cache. No per-directory `HashMap<PathBuf, Option<...>>` is needed — a significant simplification over the current `PackageImportsReducer`, which maintains its own negative-cache map for exactly this purpose.

The walk-up-and-probe pattern is **not specific to `package.json`** — it's the same shape used to find the nearest `tsconfig.json`, `bunfig.toml`, or any other config file. We generalise it as a primitive in `crates/core/src/path.rs`:

```rust
/// Walks up from `start`, probing `<ancestor>/<filename>` in the interner.
/// Returns the FileId of the first match, or None if no ancestor contains
/// the named file. The interner's keyspace is the set of discovered workspace
/// files; an absent path means the named file does not exist in this branch.
pub fn nearest_ancestor_file(
    interner: &Interner,
    start: &Path,
    filename: &str,
) -> Option<FileId>;
```

Lives as a free function in `path.rs` rather than a method on `Interner`: the interner is currently a pure string-interning datastructure with no filesystem semantics, and keeping it that way preserves the layering. Same call ergonomics either way (`path::nearest_ancestor_file(...)` vs `interner.nearest_ancestor_file(...)`).

Worst case is O(workspace depth) interner lookups, all O(1); typical case is 1–2 hops before a hit.

On top of that primitive, two `PackageJson`-typed helpers live next to `PackageJson` in `crates/core/`:

```rust
/// Lookup by manifest FileId. O(1) when the caller already knows the id.
pub fn package_json_for<'a>(facts: &'a FactsMap, id: FileId) -> Option<&'a PackageJson>;

/// Walk up from `start` to find the nearest `package.json` and return its parsed form.
pub fn nearest_package_json<'a>(
    facts: &'a FactsMap,
    interner: &Interner,
    start: &Path,
) -> Option<&'a PackageJson> {
    let id = nearest_ancestor_file(interner, start, "package.json")?;
    package_json_for(facts, id)
}
```

Reducers like `PackageImportsReducer` end up calling `nearest_package_json`. The generalisation lets future work (e.g., the inevitable `nearest_tsconfig`) reuse the primitive without duplicating walk logic; that refactor is out of scope here but explicitly unblocked.

For consumers that already have a `FileId` for the importer (most reducers do, since `FactsMap` keys are `FileId`s), a `nearest_package_json_by_id(facts, interner, importer_id)` thin wrapper resolves the id to a path first.

Direct access also exists for call sites that already hold the manifest's `FileId` (e.g., the workspace-discovery flow, which iterates over known manifests):

```rust
let pkg: &PackageJson = facts
    .get(manifest_file_id)
    .and_then(|f| f.annotations.get::<PackageJson>(PACKAGE_JSON_KEY))?;
```

In practice the typed helpers above wrap this; consumers don't see the raw annotation lookup.

Consumers migrated in this work:
- `crates/resolver/src/package_json_discovery.rs` — workspace discovery.
- `crates/resolver/src/workspace_util.rs` — workspace package metadata.
- `crates/resolver/src/typescript.rs` — `exports` map lookup.
- `crates/graph/src/reducer/builtins/package_imports.rs` — subpath imports reducer.
- `crates/graph/src/reducer/builtins/package_manager.rs` — package-manager provision.

### Lockfile composite hasher: synchronous `from_json_value`

`crates/lockfile/src/composite.rs` reads `node_modules/<pkg>/package.json` to find `peerDependencies` of installed packages. These are **not workspace files** and are not part of the facts pipeline's workspace scope.

Two options were considered:

- **(i)** Extend the facts pipeline scope to include `node_modules/*/package.json` during composite-hash runs. Heavy, leaks workspace boundaries.
- **(ii)** Use `PackageJson::from_json_value` synchronously for these one-off `node_modules` reads. These manifests are keyed by lockfile content rather than per-file changes; caching them in the facts store would mostly waste space.

**Decision: (ii).** The composite hasher continues to read `node_modules` manifests synchronously, but calls `PackageJson::from_json_value` (parsing `serde_json::Value` into the typed struct) instead of plucking fields off raw JSON. One parser implementation, even if not one cache layer. This is the only call site that needs the synchronous path; it's the reason `from_json_value` is public.

## Code to delete and interfaces to clean up

This work removes more code than it adds.

### Deletions

| File | What | Why |
|---|---|---|
| `crates/resolver/src/package_json_discovery.rs` | `extract_workspace_patterns` helper (~20 LOC) | Replaced by `pkg.workspaces` field access |
| `crates/resolver/src/package_json_discovery.rs` | The `vfs.read_to_string` + `serde_json::from_str` block in `discover()` (~15 LOC) | Replaced by `FactsMap` lookup |
| `crates/resolver/src/package_json_discovery.rs` | `ErrorCode::WorkspaceDiscoveryFailed` arms for "failed to read" and "invalid JSON" | Subsumed by the diagnostics the facts pipeline already surfaces for every data file |
| `crates/lockfile/src/composite.rs` | The ad-hoc `manifest.get("peerDependencies")` field plucking (~15 LOC) | Replaced by `pkg.peer_dependencies` access on a `PackageJson` parsed via `from_json_value` |
| `crates/graph/src/reducer/builtins/package_imports.rs` | `type PackageJsonCache = HashMap<PathBuf, Option<Arc<PackageJson>>>` and all `pkg_cache.get` / `pkg_cache.insert` plumbing in `resolve_with_cache` (~30 LOC) | Subsumed by `FactsMap` |
| `crates/graph/src/reducer/builtins/package_imports.rs` | `resolve_with_cache` helper itself | Collapses into `resolve` once the cache parameter is gone |
| `crates/graph/src/reducer/builtins/package_imports.rs` | `ctx.reducer_cache.get::<PackageJsonCache>()` / `ctx.reducer_cache.insert(pkg_cache)` clone-and-write pattern + `cache_scope()` method on this reducer | No longer needed; `ReducerCache` itself stays (used by other reducers) |
| `crates/resolver/src/types.rs` | The whole `PackageJson` + `ExportsField` + parse helpers section | Moved to `crates/core/src/package_json.rs` |
| `crates/resolver/src/types.rs::PackageJson::from_path` | Method itself | Removed; `from_json_value` replaces it for the lockfile composite hasher |

Approximate total: ~100 lines deleted, ~50 lines added (collector + `Workspaces` enum + new fields + `package_json_for` helper).

### Interface cleanups

- **`PackageJson` API.** `from_path(&Path, &dyn Vfs) -> Result<Self, Diagnostic>` is removed. Replaced by `from_json_value(&serde_json::Value) -> Self` (pure, no I/O, no diagnostics; malformed inputs produce a `PackageJson` with `None` / empty fields, mirroring serde-style permissive parsing).

- **Annotation-typed access.** `package_json_for(facts, id) -> Option<&PackageJson>` helper next to `PackageJson` in `crates/core/`, so call sites don't repeat the `annotations.get::<PackageJson>(PACKAGE_JSON_KEY)` boilerplate.

- **Generalised ancestor walk.** `path::nearest_ancestor_file(interner, start, filename) -> Option<FileId>` in `crates/core/src/path.rs`. The bespoke ancestor walk in `PackageImportsReducer::resolve` (the `for ancestor in dir.ancestors() { let pkg = ancestor.join("package.json"); ... }` loop) is replaced by a one-liner call. Future config-file lookups (tsconfig, bunfig) get to reuse the primitive instead of open-coding the walk.

- **`PackageImportsReducer` loses `cache_scope()`.** The method exists today purely to declare which slot of `ReducerCache` this reducer owns. With facts as the cache, the reducer has no `ReducerCache` slot. The trait method either becomes optional (default `None`) on the reducer trait, or this reducer returns a sentinel — decided during implementation based on how it's read.

- **`package_json_discovery.rs` shrinks dramatically.** Once `extract_workspace_patterns` and the ad-hoc parse are gone, the file is mostly `expand_workspace_globs` glue. Worth considering whether `PackageJsonWorkspaceDiscovery` collapses into a thin function in `workspace_util.rs` instead of being its own file. Decided during implementation.

- **Diagnostic codes.** `ErrorCode::MalformedPackageJson` is removed; the facts pipeline already surfaces JSON parse errors uniformly across every data file. `ErrorCode::WorkspaceDiscoveryFailed` narrows to "the workspaces field is missing or malformed-shaped" only.

### What does *not* get touched

- `ReducerCache` itself stays — used by `vitest_alias`, `package_manager`, and other reducers.
- `crates/store/` blob store, `CachedFileFact` shape, content-hash machinery — all reused unchanged. No new cache type. `package.json` flows through the same path as `bun_config`, `jest_config`, etc.
- `AstContext::Json`, `FileFilter`, `data_file_filter`, `CollectorOutput` — all reused unchanged.
- `ExportsField` parsing logic — moves with `PackageJson` but is unchanged.

## Testing

- **Unit** (`PackageJson::from_json_value`): fixtures for each new field — `peerDependencies`, both `workspaces` forms. Existing tests for `name`, `main`, `exports`, `imports`, `dependencies`, `devDependencies` move with the struct unchanged.
- **Unit** (collector): standard data-file collector tests modelled on `bun_config_collector_tests`. Fixture manifests in, `PackageJson` annotation out, with cache-hit assertions on the second invocation.
- **Unit** (conditional registration): assert `PackageJsonCollector` is absent from the registry under `core_only` and present when any of `workspaces` / `package-manager` / `package-imports` is enabled.
- **Integration** (`crates/integration-tests/`):
  - End-to-end: workspace with a root `package.json` + several workspace packages. After a `soll affected` run, assert every manifest has a `PackageJson` annotation in the facts dump.
  - Cache-hit assertion: two consecutive runs over an unchanged workspace; instrument the collector to assert zero parses on the second run.
  - Behavioural parity: workspace discovery + subpath imports + package-manager resolution produce identical graphs before and after the unification.

## Migration

The branch lands as a sequence of independently-shippable commits:

1. **Move `PackageJson` to `crates/core/`.** Pure relocation. All `use` paths updated. `from_path` and `from_json_value` both present at this point (during transition).
2. **Add new fields** (`workspaces`, `peer_dependencies`) + `Workspaces` enum. Unit tests for each.
3. **Land `PackageJsonCollector`** + `PACKAGE_JSON_KEY` annotation key + `TypeTag::PackageJson` registration. Conditional registration via `needs_package_json(config)`.
4. **Add `path::nearest_ancestor_file` + `package_json_for` + `nearest_package_json` helpers** in `crates/core/`. Unit-test against fixtures that vary the workspace depth.
5. **Migrate consumers off `from_path`.** Rewrite `package_json_discovery.rs`, `workspace_util.rs`, `typescript.rs`, `package_imports.rs`, `package_manager.rs` to read from `FactsMap` via the new helpers. Rewrite `lockfile/composite.rs` to use `from_json_value` synchronously. Delete `from_path`. Delete the local `PackageJsonCache` in `package_imports.rs` (its bespoke walk + negative cache collapse into a single `nearest_package_json` call).
6. **Cleanup pass.** Collapse `package_json_discovery.rs` if it becomes one function. Remove dead diagnostic codes.

Each step is `cargo xtask verify` green.

## Acceptance

- `PackageJson` lives in `crates/core/src/package_json.rs`, with `workspaces` and `peer_dependencies` fields.
- `PackageJsonCollector` in `crates/facts/src/custom/`, registered in the default registry conditionally via `needs_package_json(config)`.
- All three ad-hoc parsers deleted. All production consumers read from `FactsMap` (or, for the composite hasher, from `from_json_value`).
- `PackageImportsReducer`'s local `PackageJsonCache` deleted.
- `PackageJson::from_path` deleted; `from_json_value` is the synchronous constructor.
- `path::nearest_ancestor_file(interner, start, filename)` primitive in `crates/core/src/path.rs`.
- `package_json_for(facts, id)` + `nearest_package_json(facts, interner, start)` helpers next to `PackageJson` in `crates/core/`.
- Behavioural parity: identical graphs and diagnostics before/after for the existing test suite + new cache-hit assertions.
- `cargo xtask verify` green.

## Out of scope

- Additional `PackageJson` fields (`resolutions`, `overrides`, `pnpm_overrides`, `engines`, `scripts`, etc.). Added by future specs as their consumers arrive.
- The forbidden-provisions policy mechanism, `[policy]` config, and `soll check`. See `2026-05-30-forbidden-provisions-policy-design.md`.
- Caching `node_modules` manifests in the facts store (composite hasher reads them synchronously).
- Promotion of `PackageJson` to its own `crates/package-json/` crate.

## Resolved decisions

- **`Provision::is_active()`** is the runtime rollup name (`true` for `Enabled`, becoming `true` for `Enabled` and `Forbidden` once tri-state lands in the follow-up spec).
- **`PACKAGE_JSON_KEY` + `TypeTag::PackageJson`** live in the annotations registry in `crates/core/`.
- **Lockfile composite hasher** continues to read `node_modules` manifests synchronously via `from_json_value`; not promoted to a facts-pipeline input.
