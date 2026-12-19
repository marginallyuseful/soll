# soll-plugin

Plugin system for composing fact collectors, reducers, and CLI projections.

## Why this crate exists

Groups related components (fact collectors, specifier/graph/enrichment reducers, CLI projections) into cohesive units called plugins. This replaces the previous approach of manually wiring individual collectors and reducers in `compose_pipeline()` and `FactCollectorRegistry::with_defaults()`.

## Architecture

- **`Plugin` trait** -- extension point that declares what a plugin contributes.
- **`PluginRegistry`** -- owns all registered plugins, builds fact registries and reducer pipelines.
- **`PluginConfig`** -- `soll.toml` `[plugins]` section, per-plugin enable/disable and feature overrides.
- **Built-in plugins** -- jest, vitest, bun, rust, php, kotlin, python, gha, dynamic-imports.
- **`generated-sources` plugin** -- `[plugins.generated-sources]` rules map an untracked generator output to its tracked sources. An import of the output resolves to a virtual node with edges to the sources. See `docs/context/workspace-config.md`.
- **`python-cycles` plugin** -- `soll check python-cycles [--strict]` lists the import cycles of Python files, including imports inside functions. `--strict` fails on a cycle or cycle member that `python-cycles.baseline.json` at the repository root does not list. The baseline is a JSON list of cycles, each a list of paths.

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
