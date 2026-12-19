# soll-plugin

Plugin system for composing fact collectors, reducers, and CLI projections.

## Why this crate exists

Groups related components (fact collectors, specifier/graph/enrichment reducers, CLI projections) into cohesive units called plugins. This replaces the previous approach of manually wiring individual collectors and reducers in `compose_pipeline()` and `FactCollectorRegistry::with_defaults()`.

## Architecture

- **`Plugin` trait** -- extension point that declares what a plugin contributes.
- **`PluginRegistry`** -- owns all registered plugins, builds fact registries and reducer pipelines.
- **`PluginConfig`** -- `soll.toml` `[plugins]` section, per-plugin enable/disable and feature overrides.
- **Built-in plugins** -- jest, vitest, bun, rust, php, kotlin, python, pytest, gha, dynamic-imports.
- **`pytest` plugin** -- adds an edge from each pytest test file to the conftest.py files, config files and plugin modules of its session. `soll affected pytest` prints one entry for each pytest project: `rootdir`, `config`, `runAll`, `testFiles` (relative to `rootdir`) and `reasons`. `runAll` is true for a project with a config that soll cannot read, and for each project when a changed file has no node (a deleted file). A CI job runs `pytest` in `rootdir` when `runAll` is true. It runs `pytest <testFiles>` when the list is not empty. In the other cases it does not run pytest.
- **`generated-sources` plugin** -- `[plugins.generated-sources]` rules map an untracked generator output to its tracked sources. An import of the output resolves to a virtual node with edges to the sources. See `docs/context/workspace-config.md`.

## Usage

```rust
use soll_plugin::registry::PluginRegistry;
use soll_plugin::builtins::default_plugins;

let registry = PluginRegistry::new()
    .with_defaults()
    .with_config(&plugin_config);

let fact_registry = registry.build_fact_registry();
let pipeline = registry.build_pipeline(&soll_config);
```

## Development

```bash
cargo nextest run -p soll-plugin
```
