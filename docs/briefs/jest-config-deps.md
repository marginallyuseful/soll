# Jest Config Dependencies

Static analysis of Jest configuration files to model out-of-band dependencies in the import graph.

## Problem

Jest config files reference external files (transformers, globalSetup, setupFiles, etc.) that are loaded at runtime — not via `import` statements. Changes to these files are invisible to the soll import graph, causing under-reporting of affected tests.

This must be solved **statically** — soll's primary CI value is deciding whether to run Jest at all, which happens before Jest starts. Runtime introspection of Jest's resolved config is not an option.

## Decisions

### 1. Static extraction via oxc

Parse Jest config files with oxc (already used in `crates/facts/`). Extract string literals and `require.resolve(string)` calls from known config keys. Computed/spread/template values are skipped with a diagnostic annotation so the user knows what soll couldn't analyze.

### 2. New Rust crate + fact collector + graph reducer

- `crates/jest-config/`: standalone parsing crate, no graph knowledge
- `JestConfigCollector`: fact collector that runs on jest config files, stores structured extraction results as annotations
- `JestConfigReducer`: graph reducer that reads annotations, resolves references, creates star edges

### 3. Star topology through config file

Test files get an edge to their nearest Jest config file. The config file gets edges to each referenced dependency. A change to a config-referenced file propagates through the config node to all associated test files. Transitive deps of config-referenced files propagate naturally since those files are included in the graph.

### 4. Auto-detect, no config surface

Both collector and reducer are always registered. The collector's file filter restricts deep parsing to `jest.config.*` files. The reducer is a no-op when no `"jest_config"` annotations exist. Zero cost for non-Jest projects, no `soll.toml` changes needed. Embedded `package.json#jest` configs are not supported — only standalone `jest.config.*` files.

### 5. Closest-config assignment

In monorepos with multiple Jest configs, each test file is assigned to the nearest ancestor config. The reducer builds a directory → config lookup and walks upward from each test file. When only a single config file exists in the entire tree, the reducer short-circuits the ancestor walk and assigns all test files to that config directly.

### 6. Test file identification from config

Parse `testMatch` and `testPathIgnorePatterns` from the Jest config itself. The reducer compiles these into glob/regex matchers and applies them to all files in the graph. No external caller input needed to identify test files.

## Design

### `crates/jest-config/` — Config parsing crate

Pure extraction crate. Takes source code + file path, returns structured data.

#### Public types

```rust
/// Structured extraction result from a Jest config file.
pub struct JestConfig {
    /// File paths/specifiers referenced by config options.
    pub file_refs: Vec<ConfigFileRef>,
    /// testMatch glob patterns (e.g., ["**/__tests__/**/*.[jt]s?(x)"]).
    pub test_match: Vec<String>,
    /// testPathIgnorePatterns regex patterns.
    pub test_path_ignore_patterns: Vec<String>,
    /// Config keys where static extraction failed.
    pub skipped: Vec<SkippedConfigKey>,
}

/// A file reference extracted from a specific config option.
pub struct ConfigFileRef {
    /// Which config option this came from.
    pub option: ConfigOption,
    /// The extracted specifier (string literal or require.resolve argument).
    pub specifier: String,
}

/// Jest config options that reference external files.
pub enum ConfigOption {
    // Tier 1 — runtime-critical, change = test all
    Preset,
    GlobalSetup,
    GlobalTeardown,
    SetupFiles,
    SetupFilesAfterFramework,
    TestEnvironment,
    Resolver,
    TestRunner,
    Runner,
    Transform,
    // Tier 2 — lower risk but still out-of-band
    SnapshotResolver,
    SnapshotSerializers,
    DependencyExtractor,
    TestResultsProcessor,
    PrettierPath,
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

#### Parsing strategy

- **`.json`**: `serde_json` → extract known keys from the top-level object.
- **`.ts` / `.js` / `.mjs` / `.cjs`**: oxc parse → find the default export or `module.exports` assignment → walk the object literal for known property keys → for each value:
  - String literal → extract directly
  - `require.resolve("string")` → extract the argument
  - Array literal → extract each element (string or require.resolve)
  - Transform object → for each value, extract the transformer module (first element if tuple `[module, opts]`, or direct string)
  - Anything else → record a `SkippedConfigKey` with the appropriate `SkipReason`

#### Built-in environment mapping

`testEnvironment` values `"node"` and `"jsdom"` are Jest shorthand for `jest-environment-node` and `jest-environment-jsdom` packages. The parser maps these to their resolved package names and produces `ConfigFileRef` entries pointing to the package specifier, so the reducer creates external package edges. A version change to `jest-environment-jsdom` in the lockfile then propagates through the config to all associated tests.

### Fact collector filter extension for data files

The `FactCollector` trait currently filters by `Language`, which only covers `Source` files. JSON configs (`jest.config.json`) are classified as `FileCategory::Data(DataLanguage::Json)` and never reach collectors.

**Change:** Extend the `FactCollector` trait with an optional `data_file_filter()` method (default `None`). When a collector provides a data file filter, the extraction pipeline also runs the collector on matching data files. The pipeline handles JSON parsing centrally — just as it parses source files into ASTs before passing them to collectors, it parses JSON data files into `serde_json::Value` before passing them to collectors. The `CollectorContext.ast` field uses a new `AstContext::Json(serde_json::Value)` variant for data files, so the collector receives pre-parsed JSON and doesn't need to parse it itself.

This keeps the extension minimal and backwards-compatible — existing collectors are unaffected.

### `JestConfigCollector` — Fact collector

Lives in `crates/facts/src/custom/jest_config.rs`. Implements `FactCollector`.

```
name():            "JestConfig"
languages():       [TypeScript, JavaScript, TypeScriptReact, JavaScriptReact]
file_filter():     jest.config.{ts,js,mjs,cjs}
data_file_filter(): jest.config.json
ast_requirement(): FullAst (for JS/TS source files only)
```

**`collect()` behavior:**

1. For JS/TS files (`AstContext::TypeScript`): use the oxc AST from `CollectorContext`, call `jest_config::parse_js()`.
2. For JSON files (`AstContext::Json`): use the pre-parsed `serde_json::Value` from `CollectorContext`, call `jest_config::parse_json()`.
3. Store the `JestConfig` result as annotation `"jest_config"` on the file node.
4. Emit `SkippedConfigKey` entries as diagnostics.

**Registration:** Added to `FactCollectorRegistry::with_defaults()` alongside existing collectors.

**File naming limitation:** Jest supports `jest.config.{ts,js,mjs,cjs,json}` by convention. Users can also pass `--config <path>` with an arbitrary filename — soll cannot detect these. Convention-based matching covers the standard cases; non-standard config paths are not supported.

### Preset discovery during extraction

After the first extraction pass, the pipeline runs a preset discovery step:

1. Scan all `FileFact` entries for `"jest_config"` annotations.
2. For each annotation, check for `Preset` entries in `file_refs`.
3. For relative-path preset specifiers (`./`, `../`): resolve relative to the config file's directory.
4. If the resolved file exists in the file set but doesn't already have a `"jest_config"` annotation: re-run the `JestConfigCollector` on it (the pipeline already has its parsed content/AST from the first pass).
5. Repeat for nested presets (depth-limited) until no new preset files are discovered.

This ensures that local preset files referenced by relative path are processed during extraction, so the reducer can read their annotations from `ctx.facts` without re-parsing. Workspace preset specifiers (bare names like `@my-org/jest-preset`) are not resolved here — the collector has no access to workspace topology. These are deferred to the reducer.

### `JestConfigReducer` — Graph reducer

Lives in `crates/graph/src/reducer/builtins/jest_config.rs`. Implements `GraphReducer`.

**`reduce(ctx)` behavior:**

1. **Find config nodes.** Scan `ctx.facts` for files with a `"jest_config"` annotation (covers both JS/TS and JSON configs via the extended collector). If none found, return (no-op).

2. **Build config directory index.** For each config node, record its parent directory. If only one config exists, skip the index — all test files will be assigned to it directly.

3. **For each config node:**

   a. **Add `jest` package edge.** Call `ctx.graph.add_file_to_external_edge(config_id, "jest")`. This ensures that if the `jest` package itself changes (directly or transitively via lockfile diffing), all tests associated with this config are affected.

   b. **Resolve preset.** If the config has a `Preset` file ref, resolve the specifier to a local file or external package:
      - Relative path (`./`, `../`, absolute): resolve relative to the config file's directory. Create edge `config → preset-file` (`EdgeKind::Resolved`).
      - Bare specifier matching a workspace package (via `ctx.topology`): resolve to the package's entry point file. Create edge `config → preset-entry` (`EdgeKind::Resolved`).
      - Bare specifier with no workspace match: create external package edge `config → preset-package`. Emit a diagnostic noting that file references inside external presets are not analyzed. Skip deep analysis.
      
      For local presets (relative path or workspace): look up the resolved file's `"jest_config"` annotation in `ctx.facts` (populated during extraction — see "Preset discovery during extraction" below). Process the preset's `ConfigFileRef` entries — creating edges from the preset node to its referenced deps. This gives the chain `test → config → preset → globalSetup`. Nested presets are resolved recursively with a depth limit to prevent cycles.
      
      Fallback: if the resolved file has no `"jest_config"` annotation (e.g., a workspace preset whose entry point isn't named `jest.config.*` and wasn't discovered during extraction), the reducer reads the file via `ctx.vfs` and parses it with the `jest-config` crate. This should be rare — most local presets are either `jest.config.*` files or reachable via relative-path resolution during extraction.

   c. **Resolve other file refs.** For each non-preset `ConfigFileRef`:
      - If specifier starts with `./` or `../` or is absolute: resolve relative to config file's directory. Look up or create a `FileNode`. Add edge `config → dep` (`EdgeKind::Resolved`).
      - If specifier is a bare package name (e.g., `@swc/jest`): call `ctx.graph.add_file_to_external_edge(config_id, &package_name)`.

   d. **Compile test matchers.** Convert `test_match` patterns to glob matchers. Convert `test_path_ignore_patterns` to compiled regexes.

4. **Assign tests to configs.** For each file node in the graph:
   - If single config: assign directly (short-circuit).
   - Otherwise: walk from file's directory upward to find the closest config (using the directory index from step 2).
   - If a closest config is found, check the file path against that config's test matchers.
   - If the file matches `testMatch` and doesn't match any `testPathIgnorePatterns`: add edge `test_file → config_file` (`EdgeKind::Resolved`).

**Pipeline registration:** Always registered in `compose_pipeline()` as a `GraphReducer`. No config flag — the no-op check in step 1 means zero overhead for non-Jest projects.

### Graph topology example

```
monorepo/
  jest.config.ts
  setup.ts               (referenced by globalSetup)
  db-seed.ts             (imported by setup.ts)
  packages/
    foo/
      jest.config.ts
      src/
        foo.ts
        foo.test.ts

Edges created by JestConfigReducer:
  jest.config.ts        → setup.ts          (config → globalSetup dep)
  jest.config.ts        → @swc/jest         (config → transform, external)
  foo/jest.config.ts    → @swc/jest         (config → transform, external)

  packages/foo/src/foo.test.ts → foo/jest.config.ts   (test → closest config)
  (any root-level tests)       → jest.config.ts       (test → root config)

Edges from normal import analysis:
  setup.ts              → db-seed.ts        (static import)
  foo.test.ts           → foo.ts            (static import)

Propagation when db-seed.ts changes:
  db-seed.ts → setup.ts → jest.config.ts → all root-level tests
  (foo tests unaffected — different config, no dep on setup.ts)
```

### Preset handling

Jest's `preset` option (e.g., `preset: "ts-jest"`, `preset: "@my-org/jest-preset"`) loads a base config from a package. The preset can define any Tier 1/2 option internally (transform, globalSetup, setupFiles, etc.).

**Local presets** (relative paths or workspace packages): The reducer resolves the specifier to a file — either directly for relative paths, or via `ctx.topology` for workspace packages. It creates a file edge `config → preset-file` and reads the preset's `"jest_config"` annotation from `ctx.facts` (populated during extraction for relative-path presets, or present if the file happens to be named `jest.config.*`). It then processes the preset's `ConfigFileRef` entries — creating edges from the preset node to its referenced deps. This applies the same "importer key" treatment to the preset as to the consuming config. The preset file's own static imports are already in the graph via normal import analysis, so transitive deps propagate naturally. Nested presets are resolved recursively with a depth limit to prevent cycles.

**External presets** (npm packages with no workspace match): The reducer creates an external package edge `config → preset-package`. If the preset's version changes in the lockfile, all associated tests re-run. However, the file references *inside* the external preset (its globalSetup, transform targets, etc.) are not analyzed — that would require evaluating JavaScript. A diagnostic is emitted noting this limitation.

**Example with workspace preset:**
```
monorepo/
  jest.config.ts            (preset: "@my-org/jest-preset")
  packages/
    jest-preset/
      src/index.ts          (exports { transform: ..., globalSetup: "./setup.ts" })
      src/setup.ts          (the globalSetup file)
      src/db-seed.ts        (imported by setup.ts)

Edges:
  jest.config.ts → packages/jest-preset/src/index.ts     (config → preset entry)
  packages/jest-preset/src/index.ts → @swc/jest           (preset → transform, external)
  packages/jest-preset/src/index.ts → src/setup.ts        (preset → globalSetup)
  src/setup.ts → src/db-seed.ts                           (normal import)

Propagation when db-seed.ts changes:
  db-seed.ts → setup.ts → preset/index.ts → jest.config.ts → all tests
```

### External package handling

Every config node gets an edge to the `jest` external package. This ensures that if Jest itself changes (directly or transitively via lockfile diffing), all associated tests are affected.

Transform entries typically reference npm packages (`@swc/jest`, `ts-jest`, `babel-jest`). The reducer uses `add_file_to_external_edge` for these, connecting the config node to the external package node. Built-in environment shorthands (`"node"` → `jest-environment-node`, `"jsdom"` → `jest-environment-jsdom`) are mapped to their package names and produce external edges too.

### Sequencer and watch plugin

No changes needed. The import graph handles everything statically before Jest starts. The sequencer continues to work as a second layer — filtering tests within a Jest run when soll determines a subset is affected.

## Assumptions

- **String-equal specifier matching.** The collector extracts specifiers as-is. Resolution to actual file paths happens in the reducer.
- **Supported JS/TS export patterns.** The oxc-based parser handles these config export forms:
  - `module.exports = { ... }` — CJS direct object
  - `module.exports = { ... } satisfies Config` — CJS with TS satisfies
  - `export default { ... }` — ESM direct object
  - `export default { ... } satisfies Config` — ESM with TS satisfies
  - `const config = { ... }; export default config;` — ESM via variable (single-hop binding resolution within the same file; the parser finds the variable declaration and walks its initializer)
  - `const config = { ... }; module.exports = config;` — CJS via variable (same single-hop resolution)
  - Other patterns (re-exports, dynamic assignment, class-based configs) are not supported. If the parser can't find a config object literal, it emits a diagnostic and produces an empty `JestConfig`.
- **testMatch defaults.** If `testMatch` is not present in the config, use Jest's defaults: `["**/__tests__/**/*.[jt]s?(x)", "**/?(*.)+(spec|test).[jt]s?(x)"]`. If `testMatch` is present but couldn't be statically extracted, emit a skipped diagnostic.
- **No `package.json#jest` support.** Embedded Jest config in `package.json` is not supported. Only standalone `jest.config.*` files are recognized. This avoids parsing every `package.json` in the graph and keeps the file filter unambiguous.
