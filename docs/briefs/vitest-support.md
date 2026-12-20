# Vitest Support

Static analysis of Vitest configuration files to model out-of-band dependencies in the import graph — matching the depth of existing Jest support.

## Problem

Vitest config files reference external files (setupFiles, globalSetup, environments, etc.) that are loaded at runtime — not via `import` statements. Changes to these files are invisible to the soll import graph, causing under-reporting of affected tests.

Vitest also introduces features absent from Jest: in-source testing (`import.meta.vitest`), workspace/project configs, per-file environment directives (`@vitest-environment`), and resolve aliases that override import resolution. All must be modeled statically.

This must be solved **statically** — soll's primary CI value is deciding whether to run Vitest at all, which happens before Vitest starts. Runtime introspection is not an option.

## Decisions

### 1. Static extraction via oxc

Parse Vitest config files with oxc (same as Jest). Extract string literals and `require.resolve(string)` calls from known config keys. Computed/spread/template values are skipped with a diagnostic annotation. Vitest's `defineConfig()` wrapper is unwrapped to reach the inner object.

### 2. Mirror Jest architecture — parallel crates, no shared framework

- `crates/vitest-config/`: standalone parsing crate, no graph knowledge
- `VitestConfigCollector`: fact collector for vitest config and workspace files
- `VitestInSourceCollector`: fact collector detecting `import.meta.vitest` in source files
- `VitestMockCollector`: separate mock collector for `vi.mock` / `vi.unmock` / `vi.importActual` etc.
- `VitestConfigReducer`: graph reducer that reads annotations, resolves references, creates edges

Jest and Vitest implementations are fully independent to protect against API divergence.

### 3. Star topology through config file

Same as Jest: test files get an edge to their nearest Vitest config file. The config file gets edges to each referenced dependency. Changes propagate through the config node to all associated test files.

### 4. Auto-detect, no config surface

All collectors and the reducer are always registered. Collectors are gated by file filters (`vitest.config.*`, `vitest.workspace.*`). The reducer is a no-op when no `"vitest_config"` annotations exist. Zero cost for non-Vitest projects, no `soll.toml` changes needed.

### 5. Only `vitest.config.*` — no `vite.config.*`

Vitest configs embedded as the `test` property in `vite.config.*` are not supported. Only standalone `vitest.config.*` files are recognized. Same rationale as Jest's "no `package.json#jest`" decision — avoids parsing every Vite config in the graph.

### 6. Workspace support

`vitest.workspace.*` files are parsed. Glob patterns are expanded to find project config files. Inline project configs are treated as standalone configs located at the workspace file's directory. Workspace file gets edges to each project config.

### 7. Full resolver integration for aliases

`resolve.alias` and `test.alias` from Vitest configs are fed into the resolver as an `AliasMap`. Aliases are positioned before tsconfig `paths` in the resolution chain (matching Vitest's behavior). `test.alias` overrides `resolve.alias` for test files only. Aliases are scoped to the nearest config via closest-config assignment.

## Design

### `crates/vitest-config/` — Config parsing crate

Pure extraction crate. Takes source code + file path, returns structured data. No graph knowledge.

#### Public types

```rust
/// Structured extraction result from a Vitest config file.
pub struct VitestConfig {
    /// File paths/specifiers referenced by config options.
    pub file_refs: Vec<ConfigFileRef>,
    /// Test file include glob patterns (default: ["**/*.test.{js,ts,mjs,mts}", "**/*.spec.{js,ts,mjs,mts}"]).
    pub include: Vec<String>,
    /// Test file exclude glob patterns.
    pub exclude: Vec<String>,
    /// In-source testing glob patterns (includeSource).
    pub include_source: Vec<String>,
    /// Benchmark include glob patterns.
    pub benchmark_include: Vec<String>,
    /// Benchmark exclude glob patterns.
    pub benchmark_exclude: Vec<String>,
    /// Typecheck include glob patterns.
    pub typecheck_include: Vec<String>,
    /// Typecheck exclude glob patterns.
    pub typecheck_exclude: Vec<String>,
    /// Resolve aliases: (find pattern, replacement path).
    pub resolve_aliases: Vec<AliasEntry>,
    /// Test-specific aliases that override resolve aliases during test execution.
    pub test_aliases: Vec<AliasEntry>,
    /// Config keys where static extraction failed.
    pub skipped: Vec<SkippedConfigKey>,
}

/// An import alias entry from Vitest config.
pub struct AliasEntry {
    /// The alias pattern (exact string or regex).
    pub find: String,
    /// The replacement path (may contain $1-style backreferences for regex patterns).
    pub replacement: String,
}

/// A file reference extracted from a specific config option.
pub struct ConfigFileRef {
    /// Which config option this came from.
    pub option: ConfigOption,
    /// The extracted specifier (string literal or require.resolve argument).
    pub specifier: String,
}

/// Vitest config options that reference external files.
pub enum ConfigOption {
    // Tier 1 — runtime-critical
    SetupFiles,
    GlobalSetup,
    Environment,
    // Tier 2 — snapshot/coverage/reporters
    SnapshotSerializers,
    CoverageProvider,
    CoverageReporter,
    Reporters,
    TypecheckChecker,
    // Tier 3 — extended
    BrowserProvider,
}

/// A config key whose value couldn't be statically extracted.
pub struct SkippedConfigKey {
    /// The config key name (e.g., "globalSetup").
    pub option: String,
    /// Why extraction failed.
    pub reason: SkipReason,
}

pub enum SkipReason {
    /// Value is a function call or expression (not a string literal or require.resolve).
    ComputedValue,
    /// Value uses spread syntax (e.g., ...baseConfig).
    SpreadElement,
    /// Value is a template literal with expressions.
    TemplateLiteral,
    /// Array contains non-static elements.
    NonStaticArray,
}
```

#### Workspace types

```rust
/// Structured extraction result from a vitest.workspace.* file.
pub struct VitestWorkspace {
    /// Glob patterns referencing project directories or config files.
    pub project_globs: Vec<String>,
    /// Inline project configs (parsed same as VitestConfig).
    pub inline_projects: Vec<VitestConfig>,
    /// Config keys where static extraction failed.
    pub skipped: Vec<SkippedConfigKey>,
}
```

#### Parsing strategy

- **`.json`** (workspace only): `serde_json` → extract array of strings (globs) and objects (inline configs).
- **`.ts` / `.js` / `.mjs` / `.cjs` / `.mts`**: oxc parse → find default export or `module.exports` → walk object literal for known property keys.
- Same single-hop variable binding resolution and type wrapper unwrapping as jest-config.

#### Key differences from Jest parsing

1. **`test` property nesting**: Vitest wraps test options under a `test` property in the config object (e.g., `export default { test: { include: [...] } }`). Some options like `resolve` are top-level. The parser navigates both levels.
2. **`defineConfig` wrapper**: Vitest configs commonly use `defineConfig({ test: { ... } })`. The parser unwraps this call expression to get the inner object.
3. **Alias arrays**: `resolve.alias` can be an object (`{ '@utils': './src/utils' }`) or an array of `{ find, replacement }` entries. Both forms are handled.
4. **Environment mapping**: `"node"` → no external edge (built into Vitest). `"jsdom"` → `jsdom`. `"happy-dom"` → `happy-dom`. `"edge-runtime"` → `@edge-runtime/vm`. Anything else → `vitest-environment-${name}`.
5. **Workspace files**: Export an array (globs + inline configs) rather than an object. Separate parse path.

### `VitestConfigCollector` — Fact collector

Lives in `crates/facts/src/custom/vitest_config.rs`. Implements `FactCollector`.

```
name():            "VitestConfig"
languages():       [TypeScript, JavaScript]
file_filter():     vitest.config.{ts,js,mjs,cjs,mts}
                   vitest.workspace.{ts,js,mjs,cjs,mts}
data_file_filter(): vitest.workspace.json
ast_requirement(): FullAst
```

**`collect()` behavior:**

1. Determine file type from filename:
   - `vitest.config.*` → call `vitest_config::parse_config()`, store as annotation `"vitest_config"`
   - `vitest.workspace.*` → call `vitest_config::parse_workspace()`, store as annotation `"vitest_workspace"`
2. For JSON workspace files (`AstContext::Json`): parse the array directly.
3. Emit `SkippedConfigKey` entries as diagnostics.

**Registration:** Added to `FactCollectorRegistry::with_defaults()` alongside existing collectors. Always on, zero cost for non-Vitest projects (file filter gates deep parsing).

### `VitestMockCollector` — Mock detection

Lives in `crates/facts/src/custom/vitest_mock.rs`. Implements `FactCollector`.

```
name():            "VitestMock"
languages():       [TypeScript, JavaScript]
file_filter():     None (runs on all TS/JS files)
ast_requirement(): FullAst
```

**`collect()` behavior:**

Always registered, runs on all TS/JS files regardless of whether a Vitest config exists. The collector's cost is near-zero (AST walk with early exit if no `vi` identifier found). The reducer gates on config presence — mock annotations are ignored when no `"vitest_config"` annotation exists anywhere in the project. This avoids a two-pass pipeline change while achieving the same net effect: no graph edges created in non-Vitest projects.

Walks the AST looking for `vi.*` call expressions with string literal first arguments:

| Call | Action |
|------|--------|
| `vi.mock(specifier)` | `ImportAction::Add` |
| `vi.doMock(specifier)` | `ImportAction::Add` |
| `vi.unmock(specifier)` | `ImportAction::Add` |
| `vi.doUnmock(specifier)` | `ImportAction::Add` |
| `vi.importActual(specifier)` | `ImportAction::Add` |
| `vi.importMock(specifier)` | `ImportAction::Add` |

No call removes an edge.

Net action computation: `removed = (mocked ∪ doMocked) − unmocked − doUnmocked − importActual'd`

**Detection pattern:** Checks for `vi` as a direct identifier. Does not verify the import source — the identifier name is sufficient (same approach as Jest collector with `jest`).

### `VitestInSourceCollector` — In-source test and per-file annotation detection

Lives in `crates/facts/src/custom/vitest_in_source.rs`. Implements `FactCollector`.

```
name():            "VitestInSource"
languages():       [TypeScript, JavaScript]
file_filter():     None (runs on all TS/JS files)
ast_requirement(): FullAst
```

Same activation model as `VitestMockCollector` — always runs, reducer gates on config presence.

**`collect()` behavior:**

1. **In-source test detection (AST).** Walk the AST looking for `MemberExpression` nodes where the object is a `MetaProperty` (`import.meta`) and the property is `vitest`. If found, store annotation `"vitest_in_source": true`.

2. **Per-file environment directive (comment parsing).** Parse leading comments (line comments `//` and block comments `/** */`) before the first code statement. Look for `@vitest-environment <name>` within those comments. This matches Vitest's internal behavior: the directive is parsed from the file's leading docblock/comments only, not from arbitrary positions in the source. If found, store annotation `"vitest_environment": "<name>"`.

3. The reducer correlates these annotations with config globs and environment mapping respectively.

### `VitestConfigReducer` — Graph reducer

Lives in `crates/graph/src/reducer/builtins/vitest_config.rs`. Implements `GraphReducer`.

**`reduce(ctx)` behavior:**

**Step 1: Find config and workspace nodes.** Scan `ctx.facts` for files with `"vitest_config"` or `"vitest_workspace"` annotations. If none found, return (no-op).

**Step 2: Resolve workspace projects.** For each workspace annotation:
1. Expand `project_globs` against the file tree to find project directories/config files.
2. For glob results that are directories: look for `vitest.config.*` in that directory.
3. Create edges: `workspace_file → project_config_file`.
4. Inline project configs from the workspace file are treated as standalone configs located at the workspace file's directory.

**Step 3: Build config directory index.** For each config node, record its parent directory. Single-config short-circuit when only one exists.

**Step 4: For each config node:**

a. **Add `vitest` package edge.** `ctx.graph.add_file_to_external_edge(config_id, "vitest")`.

b. **Resolve file refs.** For each `ConfigFileRef`:
   - Relative path (`./`, `../`): resolve relative to config file's directory. Create edge `config → dep` (`EdgeKind::Resolved`).
   - Bare specifier: create external package edge `config → package`.

c. **Resolve environment.** Apply built-in mapping:
   - `"node"` → no edge (covered by `vitest` package edge)
   - `"jsdom"` → external edge to `jsdom`
   - `"happy-dom"` → external edge to `happy-dom`
   - `"edge-runtime"` → external edge to `@edge-runtime/vm`
   - Anything else → external edge to `vitest-environment-${name}`

d. **Compile test matchers.** Compile `include` and `exclude` patterns into a `globset::GlobSet` (from the `globset` crate). `GlobSet` builds an Aho-Corasick automaton that matches multiple patterns simultaneously in a single pass, rather than checking each pattern individually. This is used for both Vitest and Jest (backported) test file matching.

e. **Compile in-source matchers.** Compile `includeSource` patterns into a `GlobSet`.

**Step 5: Assign test files to configs.** For each file node in the graph:
1. Find closest config (ancestor walk, same algorithm as Jest).
2. Check file path against that config's `include` / `exclude` globs.
3. If match: add edge `test_file → config_file`.
4. If the file has `"vitest_in_source": true` AND matches the config's `includeSource` globs: add edge `source_file → config_file`.

**Step 6: Per-file environment directives.** For each file assigned to a config:
1. Check if the file has a `"vitest_environment"` annotation (set by `VitestInSourceCollector`).
2. Resolve the annotation value using the environment mapping from Step 4c.
3. Create edge `test_file → environment_package` (external edge).

**Step 7: Benchmark and typecheck file assignment.** Files matching `benchmark_include` / `benchmark_exclude` or `typecheck_include` / `typecheck_exclude` → edge to closest config.

### Alias integration in the resolver

#### Current resolution chain

1. Relative paths → filesystem resolution
2. tsconfig `paths` → pattern matching + substitution
3. `package.json` `exports` → conditional exports resolution
4. Node module resolution → `node_modules` walk

#### New resolution chain

1. Relative paths → filesystem resolution
2. **Vitest `test.alias`** → override for test files (new)
3. **Vitest `resolve.alias`** → pattern matching + substitution (new)
4. tsconfig `paths` → pattern matching + substitution
5. `package.json` `exports` → conditional exports resolution
6. Node module resolution → `node_modules` walk

#### Alias source

The reducer passes extracted aliases to the resolver as a lookup table. The resolver receives aliases as an abstract `AliasMap` — no knowledge of Vitest.

```rust
/// A set of import aliases from an external source.
pub struct AliasMap {
    entries: Vec<AliasEntry>,
}

pub struct AliasEntry {
    /// Match pattern — exact string or regex.
    pub find: String,
    /// Replacement path (may contain $1-style backreferences for regex patterns).
    pub replacement: String,
}
```

#### Test file vs non-test file resolution

The reducer sets a `"vitest_aliases"` annotation on each file after closest-config assignment. This annotation contains the applicable `AliasMap` for that file:
- **Test files** (matched by config's `include` globs): annotation contains merged aliases — `test.alias` entries first, then `resolve.alias` entries as fallback.
- **Non-test files** within a config's scope: annotation contains `resolve.alias` entries only.
- **Files outside any config's scope**: no annotation (resolver skips alias step).

The resolver reads the `"vitest_aliases"` annotation from the file's facts. This keeps the resolver decoupled from Vitest — it only knows about `AliasMap`, not about Vitest configs or test-file classification.

#### Scoping aliases to configs

In monorepos with multiple vitest configs, each config may define different aliases. The closest-config assignment determines which alias set applies to which files. The resolver receives a per-file alias map.

#### Regex aliases

Vitest supports regex patterns in `find` (e.g., `{ find: /^@components\/(.*)/, replacement: './src/components/$1' }`). Regex literals are extracted from the AST by the config parser. The resolver compiles them with the `regex` crate and applies backreference substitution. Non-extractable regex patterns are recorded as `SkippedConfigKey`.

### Auto-detection and pipeline registration

#### Zero-config detection

All Vitest collectors are always registered. The fact collection pipeline is single-pass with no inter-collector communication, so collectors cannot gate on each other's output. Instead, all collectors run unconditionally, and the reducer gates on config presence — annotations from `VitestMockCollector` and `VitestInSourceCollector` are ignored when no `"vitest_config"` annotation exists anywhere. The cost of running collectors in non-Vitest projects is near-zero (early-exit AST walks).

| Component | Gate | Cost when unused |
|-----------|------|------------------|
| `VitestConfigCollector` | file filter: `vitest.config.*`, `vitest.workspace.*` | Zero — never enters `collect()` |
| `VitestMockCollector` | AST walk for `vi.*` calls | Near-zero — early exit if no `vi` identifier |
| `VitestInSourceCollector` | AST walk for `import.meta.vitest` + comment parse | Near-zero — early exit if no `import.meta` |
| `VitestConfigReducer` | checks for `"vitest_config"` annotations | Zero — returns immediately if none found |

#### Coexistence with Jest

Both pipelines run independently. Each produces its own annotation namespace. A file matched by both runners gets edges to both configs. No conflict resolution needed.

#### Registration order

In `FactCollectorRegistry::with_defaults()`:
1. `JestMockCollector`
2. `JestConfigCollector`
3. `VitestMockCollector`
4. `VitestInSourceCollector`
5. `VitestConfigCollector`

In `compose_pipeline()` reducers:
1. `JestConfigReducer`
2. `VitestConfigReducer`

### Graph topology example

```
monorepo/
  vitest.workspace.ts
  vitest.config.ts           (root config)
  setup.ts                   (referenced by setupFiles)
  packages/
    ui/
      vitest.config.ts       (environment: "happy-dom")
      src/
        Button.tsx
        Button.test.tsx      (imports Button.tsx)
        utils.ts             (contains import.meta.vitest)

Edges created by VitestConfigReducer:
  vitest.workspace.ts      → vitest.config.ts              (workspace → project)
  vitest.workspace.ts      → packages/ui/vitest.config.ts  (workspace → project)
  vitest.config.ts         → setup.ts                      (config → setupFiles dep)
  vitest.config.ts         → vitest (external)             (config → vitest package)
  ui/vitest.config.ts      → happy-dom (external)          (config → environment)
  ui/vitest.config.ts      → vitest (external)             (config → vitest package)

  ui/src/Button.test.tsx   → ui/vitest.config.ts           (test → closest config)
  ui/src/utils.ts          → ui/vitest.config.ts           (in-source test → closest config)

Edges from normal import analysis:
  Button.test.tsx          → Button.tsx                     (static import)

Propagation when setup.ts changes:
  setup.ts → vitest.config.ts → all root-level tests
  (ui tests unaffected — different config)
```

## Scope

| Feature | In scope | Notes |
|---------|----------|-------|
| `vitest.config.*` parsing (JS/TS) | Yes | oxc, same approach as Jest |
| `vitest.workspace.*` parsing | Yes | Glob + inline project resolution |
| `include` / `exclude` (test discovery) | Yes | Replaces Jest's `testMatch` / `testPathIgnorePatterns` |
| `includeSource` (in-source testing) | Yes | AST detection + glob correlation |
| `setupFiles` / `globalSetup` | Yes | Config → dep edges |
| `environment` (config + per-file) | Yes | Built-in mapping + `@vitest-environment` comments |
| `vi.mock` / `vi.unmock` / `vi.importActual` etc. | Yes | Separate `VitestMockCollector` |
| `resolve.alias` / `test.alias` | Yes | Resolver integration with per-file scoping |
| `snapshotSerializers` | Yes | Config → dep edge |
| `coverage.provider` / `coverage.reporter` | Yes | Config → dep/external edges |
| `reporters` (custom paths) | Yes | Config → dep edge |
| `typecheck.include` / `typecheck.exclude` / `typecheck.checker` | Yes | Glob matching + config edge |
| `benchmark.include` / `benchmark.exclude` | Yes | Glob matching + config edge |
| `browser.provider` | Yes | Config → external package edge |
| `deps.inline` / `deps.external` | No | Runtime behavior, no graph edges |
| `vite.config.*` (with `test` property) | No | Only standalone `vitest.config.*` |
| `package.json` embedded config | No | Not supported |
| Fixtures (`test.extend()`) | No | Code-level pattern, not config edge |
| Snapshot file tracking | No | Not modeled for Jest either |
| `import.meta.glob` | No | Significant parsing effort, niche |
| `globset` migration for Jest | Yes | Backport `globset::GlobSet` to Jest reducer, replacing custom `glob_match_bytes` |

## Assumptions

- **String-equal specifier matching.** The collector extracts specifiers as-is. Resolution to actual file paths happens in the reducer.
- **Supported export patterns.** Same as jest-config: `module.exports = { ... }`, `export default { ... }`, single-hop variable binding, `satisfies`/`as` unwrapping. Additionally: `defineConfig({ ... })` call expression unwrapping.
- **`include` defaults.** If `include` is not present, use Vitest's defaults: `["**/*.test.{js,ts,mjs,mts}", "**/*.spec.{js,ts,mjs,mts}"]`. If present but not extractable, emit a skipped diagnostic.
- **No `vite.config.*` support.** Only standalone `vitest.config.*` files are recognized.
- **Alias precedence.** Vitest aliases take precedence over tsconfig `paths`, matching Vitest's actual resolution behavior.
- **Workspace glob expansion.** Workspace project globs are expanded against the discovered file tree. Directories containing a `vitest.config.*` file are treated as project roots.
- **Glob matching via `globset`.** Both Vitest and Jest reducers use `globset::GlobSet` for test file pattern matching. The Jest reducer's custom `glob_match_bytes` implementation is replaced as part of this work. Performance should be validated on a large repo.
- **Collector activation model.** All Vitest collectors run unconditionally (single-pass pipeline constraint). The reducer gates on config presence — annotations are ignored when no Vitest config exists. This avoids a two-pass architecture change while achieving zero net cost in non-Vitest projects.
