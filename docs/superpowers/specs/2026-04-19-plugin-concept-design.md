# Plugin Concept — Design Spec

## Overview

Introduce a `Plugin` trait that groups related fact collectors, reducers, and optional CLI projections into a single cohesive unit. This is an **organizational** change — plugins are compile-time Rust crates statically linked into the soll binary. No dynamic loading.

The motivation is to co-locate code that logically belongs together. Today, Jest support is scattered across `JestMockCollector` + `JestConfigCollector` (in `crates/facts`) and `JestConfigReducer` (in `crates/graph`). The plugin concept gives each domain a single entry point that declares everything it contributes.

## Decisions

- **Compile-time only** — plugins are Rust crates compiled into the binary.
- **Organization-driven** — the primary goal is grouping related code, not third-party extensibility.
- **Core reducers stay outside plugins** — `ExactMatchReducer`, `FileRelativeReducer`, `ExtensionProbeReducer`, `PackageManagerReducer`, `WorkspaceReducer`, `TsconfigPathsReducer` remain as core infrastructure composed directly in the pipeline.
- **Plugin-level config with per-feature overrides** — `soll.toml` enables/disables plugins and can toggle individual features within a plugin.
- **Optional CLI projections** — plugins can contribute data providers for `soll affected <plugin>` and `soll inspect <plugin>`. Not every plugin needs projections.

## Section 1: Plugin Trait

```rust
/// A compile-time plugin that groups related fact collectors, reducers,
/// and optional CLI projections into a single cohesive unit.
pub trait Plugin: Send + Sync {
    /// Unique kebab-case identifier used in config and CLI (e.g., "jest", "gha").
    fn name(&self) -> &str;

    /// Fact collectors this plugin contributes.
    /// Empty vec is valid — not every plugin needs custom fact extraction.
    /// Called once during pipeline construction. The `enabled` set contains
    /// the feature names that are active after applying config overrides.
    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>>;

    /// Specifier reducers this plugin contributes.
    fn specifier_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn SpecifierReducer>>;

    /// Graph reducers this plugin contributes.
    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>>;

    /// Enrichment reducers this plugin contributes.
    fn enrichment_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>>;

    /// Plugin-specific projection for `soll affected <plugin>`.
    /// Returns `None` if this plugin does not support affected projections.
    fn affected_projection(&self, ctx: &ProjectionContext)
        -> Option<Box<dyn erased_serde::Serialize>>;

    /// Plugin-specific projection for `soll inspect <plugin>`.
    /// Returns `None` if this plugin does not support inspect projections.
    fn inspect_projection(&self, ctx: &ProjectionContext)
        -> Option<Box<dyn erased_serde::Serialize>>;

    /// Declares configurable features within this plugin.
    /// Keys are kebab-case feature names (e.g., "mock-detection").
    fn features(&self) -> Vec<PluginFeature>;
}
```

### PluginFeature

```rust
pub struct PluginFeature {
    /// Kebab-case name (e.g., "mock-detection").
    pub name: String,
    /// Human-readable description for diagnostics and docs.
    pub description: String,
    /// Whether this feature is enabled by default.
    pub default_enabled: bool,
}
```

### ProjectionContext

Bundles everything a projection function needs to produce plugin-specific output without re-running the pipeline:

```rust
pub struct ProjectionContext<'a> {
    /// The fully-built import graph.
    pub graph: &'a ImportGraph,
    /// The computed affected set (present for `affected` projections, absent for `inspect`).
    pub affected: Option<&'a AffectedSet>,
    /// Per-file facts.
    pub facts: &'a FactsMap,
    /// String interner for resolving FileId/SymbolId to strings.
    pub interner: &'a Interner,
    /// The file being inspected (present for `inspect` projections, absent for `affected`).
    pub inspected_file: Option<FileId>,
    /// Workspace root path.
    pub root: &'a Path,
}
```

## Section 2: Plugin Registry

The `PluginRegistry` replaces `FactCollectorRegistry::with_defaults()` and the plugin portions of `compose_pipeline()` as the single composition point.

```rust
pub struct PluginRegistry {
    plugins: Vec<Box<dyn Plugin>>,
    /// Per-plugin feature overrides from config.
    overrides: HashMap<String, HashMap<String, bool>>,
}
```

### Key methods

- `add(plugin)` — register a plugin.
- `with_config(config)` — apply per-plugin feature overrides from `soll.toml`.
- `build_fact_registry()` — collect `fact_collectors()` from all enabled plugins into a `FactCollectorRegistry`.
- `build_pipeline(config)` — collect all reducer types from enabled plugins, return them for `compose_pipeline()` to append after core reducers.
- `get(name)` — look up a plugin by name (for CLI projection dispatch).
- `names()` — list all registered plugin names (for CLI help and validation).
- `enabled_features(plugin_name)` — compute the effective feature set for a plugin by merging its declared defaults with config overrides.

### Composition flow

1. Core reducers are composed by `compose_pipeline()` as before (ExactMatch, FileRelative, ExtensionProbe, PackageManager, Workspace, TsconfigPaths).
2. `compose_pipeline()` receives the `PluginRegistry` and appends plugin-contributed reducers after core reducers, in plugin registration order.
3. `FactCollectorRegistry` is built from `registry.build_fact_registry()` instead of `with_defaults()`.

## Section 3: Config Model

### soll.toml

The `[plugins]` section enables/disables plugins and overrides features:

```toml
# Enable plugins (all enabled by default when not specified)
[plugins]
jest = true          # enable with all defaults
vitest = true
bun = true
gha = true
rust = true
php = true
kotlin = true

# Per-feature overrides
[plugins.jest]
mock-detection = false    # disable jest.mock() collector
config-resolution = true  # keep jest.config wiring (default)
```

### SollConfig changes

```rust
/// Plugin configuration section.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginConfig {
    /// Per-plugin settings. Key is plugin name.
    /// `true` / `false` enables/disables the entire plugin.
    /// A table value enables the plugin with feature overrides.
    #[serde(flatten)]
    pub plugins: HashMap<String, PluginEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PluginEntry {
    /// Simple enable/disable.
    Enabled(bool),
    /// Enable with feature overrides.
    Features(HashMap<String, bool>),
}
```

`SollConfig` gains a `plugins: PluginConfig` field. The existing `resolve` and `analysis` sections are unaffected — they continue to control core reducers.

## Section 4: CLI Integration

### Subcommand structure

Plugins contribute projections accessed as `soll <command> <plugin>`:

```
soll affected gha          # GHA plugin's affected projection (jobs to execute)
soll inspect gha            # GHA plugin's inspect projection (job graph)
soll affected               # core affected (unchanged, returns files)
soll inspect <file>         # core inspect (unchanged, returns edges)
```

### Implementation

The CLI uses clap's subcommand mechanism. The `affected` and `inspect` commands gain an optional trailing positional argument for the plugin name:

```rust
#[derive(Args, Debug)]
struct AffectedArgs {
    /// Plugin projection name (e.g., "gha").
    /// When provided, delegates to the plugin's affected_projection().
    #[arg(value_name = "PLUGIN")]
    plugin: Option<String>,
    // ... existing args unchanged ...
}
```

When `plugin` is `Some`:
1. Look up the plugin in the registry.
2. Build the graph as normal.
3. Compute the affected set as normal.
4. Call `plugin.affected_projection(&ctx)`.
5. If `None`, error: "plugin '{name}' does not support affected projections."
6. If `Some(data)`, serialize into the standard `{ errors, data, timing }` envelope.

When `plugin` is `None`: existing behavior, unchanged.

### GHA projections

`soll affected gha` returns:

```json
{
  "data": {
    "jobs": [
      {
        "workflow": ".github/workflows/ci.yml",
        "job": "build",
        "annotations": {}
      }
    ]
  },
  "errors": [],
  "timing": { ... }
}
```

`soll inspect gha` returns:

```json
{
  "data": {
    "jobs": [
      {
        "workflow": ".github/workflows/ci.yml",
        "job": "build",
        "needs": ["lint"],
        "actions": ["actions/checkout@v4"],
        "annotations": {}
      }
    ]
  },
  "errors": [],
  "timing": { ... }
}
```

Both follow the standard envelope. The `data` field contains plugin-specific content, type-erased via `erased_serde::Serialize`.

## Section 5: Built-in Plugins

### Plugin inventory

| Plugin | Fact Collectors | Specifier Reducers | Graph Reducers | Enrichment Reducers | Projections |
|--------|----------------|-------------------|----------------|--------------------|-----------  |
| `jest` | `JestMockCollector`, `JestConfigCollector` | — | `JestConfigReducer` | — | none (future) |
| `vitest` | `VitestConfigCollector`, `VitestMockCollector`, `VitestInSourceCollector` | `VitestAliasReducer` | `VitestConfigReducer` | — | none (future) |
| `bun` | `BunConfigCollector`, `BunMockCollector` | — | `BunConfigReducer` | — | none (future) |
| `rust` | `RustCfgCollector`, `RustTestDetector`, `RustMacroUseCollector`, `RustVisibilityCollector` | `RustReducer` | — | `RustTestFilterEnricher` | none (future) |
| `php` | `PhpExportCollector` | `PhpReducer` | — | — | none (future) |
| `kotlin` | — | `KotlinReducer` | — | — | none (future) |
| `gha` | — | `GhaReducer` | — | — | `affected`, `inspect` |
| `dynamic-imports` | `DynamicRequireCollector`, `ReactLazyCollector` | — | — | — | none |

### Feature declarations

Each plugin declares its toggleable features. Examples:

- **jest**: `mock-detection` (default: on), `config-resolution` (default: on)
- **vitest**: `mock-detection` (default: on), `config-resolution` (default: on), `alias-resolution` (default: on), `in-source-testing` (default: on)
- **rust**: `cfg-propagation` (default: on), `test-detection` (default: on), `macro-use` (default: on), `visibility` (default: on), `test-filters` (default: on)
- **gha**: no features (always-on when plugin is enabled)
- **dynamic-imports**: `require-detection` (default: on), `lazy-detection` (default: on)

## Section 6: Crate Structure

The `Plugin` trait, `PluginRegistry`, `PluginFeature`, `ProjectionContext`, and config types live in a new `crates/plugin` crate.

```
crates/plugin/
  src/
    lib.rs          # re-exports
    traits.rs       # Plugin trait, PluginFeature, ProjectionContext
    registry.rs     # PluginRegistry
    config.rs       # PluginConfig, PluginEntry
```

This crate depends on `soll_core`, `soll_facts` (for `FactCollector`), and `soll_graph` (for reducer traits, `ImportGraph`, `AffectedSet`). It does **not** depend on `soll_cli`.

Each built-in plugin is implemented directly in `crates/plugin/src/builtins/`:

```
crates/plugin/src/builtins/
  mod.rs            # default_plugins() function
  jest.rs
  vitest.rs
  bun.rs
  rust.rs
  php.rs
  kotlin.rs
  gha.rs
  dynamic_imports.rs
```

The plugin implementations import their collectors/reducers from `soll_facts` and `soll_graph` — the existing code stays where it is. The plugin just wires them together.

`crates/cli` depends on `crates/plugin` and uses the registry for pipeline construction and projection dispatch.

## Section 7: Migration Path

1. Add `crates/plugin` with the trait, registry, and config types.
2. Implement built-in plugins that wrap existing collectors/reducers (no code moves, just new wiring).
3. Refactor `compose_pipeline()` to accept a `&PluginRegistry` and delegate plugin reducer assembly to it.
4. Refactor `FactCollectorRegistry` construction in the CLI to use `registry.build_fact_registry()`.
5. Add `[plugins]` section to `SollConfig` and wire deserialization.
6. Add plugin projection dispatch to CLI `affected` and `inspect` subcommands.
7. Implement GHA projections (affected: jobs to execute, inspect: job graph with annotations).
8. Update `soll diagnose` to recommend plugin config.
9. Deprecate `--collector` CLI flag in favor of `--plugin` flag (e.g., `--plugin jest.mock-detection=false`). The old `--collector` flag continues to work for one release cycle with a deprecation warning.

## Non-goals

- Dynamic plugin loading (`.dylib`/`.so`).
- Third-party plugin API stability guarantees.
- Plugin-contributed flags on existing subcommands (only projections via `soll <cmd> <plugin>`).
- Projections for jest/vitest/bun/rust/php/kotlin (future work).
