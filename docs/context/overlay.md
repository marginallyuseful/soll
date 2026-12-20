# Overlay of `soll affected` on the cached graph

After an uncommitted edit, `soll affected --changed <file>` can reuse the cached graph of HEAD. This is the overlay. The code is in `crates/graph/src/dirty_overlay.rs` and `crates/graph/src/cached_builder.rs`.

Any dirty set that fails a precondition keeps the full rebuild. The reason is in `timing.overlayFallback`.

## Preconditions

All of these must hold. The first one that fails gives the fallback reason.

| Precondition | Fallback reason |
| --- | --- |
| No active plugin reads other files (`PluginRegistry::reads_other_files`). | `generated-plugin` |
| Every dirty path is in the `--changed` list. | `dirty-outside-changed` |
| The manifest of HEAD has a graph. | `no-cached-graph` |
| The stored OID snapshot differs from the index only at the dirty paths. | `oid-snapshot` |
| Every dirty path is a tracked regular file with a source extension (`ts tsx mts cts js jsx mjs cjs`). No add, no delete, no staged new file. | `not-source-edit` |
| No registered collector claims a dirty path through a file filter (`FactCollectorRegistry::claims_path`). | `config-input` |
| The cached graph has no cross-file annotation for a dirty path (`FactCollectorRegistry::cross_file_annotation_keys`). | `config-input` |
| The graph key matches HEAD, the file set, the soll.toml hash, the plugin snapshots and the soll source hash. | `graph-key` |

Each dirty file is a seed of the closure. The closure follows no symbol pruning through a dirty file.

## Cross-file annotations

A collector that writes an annotation that depends on other files must return its key names from `FactCollector::writes_cross_file_annotations`. The default is an empty list.

- Config collectors (jest, vitest, bun, playwright, tsconfig) return their config keys.
- The generated-file collector returns `generated_header` and `generated`.
- `vite_config` and `css_pipeline_config` are not declared. Their collectors set the marker on every parsed file. A file filter claims the config files of both.
- `generated-output` has no collector. `PluginRegistry::reads_other_files` covers it.

A collector without a file filter and without a declaration gets no detection.

## Tests

- `crates/cli/tests/overlay_affected_tests.rs` checks the overlay against a fresh build (`--no-cache`).
- `crates/graph/tests/overlay_cross_file_annotation_tests.rs` checks that a declared annotation blocks the overlay.
- `crates/graph/tests/dirty_overlay_tests.rs` checks the edit blocker and the declared keys of the default collectors.

Widen the overlay only with a case in `overlay_affected_tests.rs`.
