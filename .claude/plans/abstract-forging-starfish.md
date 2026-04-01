# Plan: Remove pre-facts GraphBuilder

## Context

The file-facts plan (23 tasks) introduced `FactsPipelineBuilder` as a drop-in replacement for the old `GraphBuilder`. Equivalence tests confirmed both produce identical results. The old builder and its supporting code should now be removed to avoid maintaining two parallel architectures.

## What to remove

### Delete entirely
- `crates/graph/src/build.rs` — old GraphBuilder + is_test_file_path
- `crates/graph/src/hash.rs` — hash_graph_files (hashing moved to facts extraction)
- `crates/graph/tests/build_tests.rs` — old builder tests
- `crates/graph/tests/hash_tests.rs` — old hash tests
- `crates/graph/tests/relative_import_graph_tests.rs` — old builder tests
- `crates/graph/tests/equivalence_tests.rs` — no longer needed (proved equivalence)
- `crates/graph/tests/equivalence_proptest.rs` — no longer needed
- `crates/graph/tests/scaffold_tests.rs` — if it references old types

### Migrate callers (2 production files)
1. **`crates/napi/src/graph_api.rs:55`** — `GraphBuilder::new().build(files, &resolver, &fs)` → `FactsPipelineBuilder::new().build(files, root, &topology, &fs)`
2. **`crates/integration-tests/src/suite.rs:57`** — same migration

### Update exports
- `crates/graph/src/lib.rs` — remove `pub mod build`, `pub mod hash`, remove `GraphBuilder` from re-exports. Move `GraphBuildResult` to `facts_pipeline.rs` or keep as a shared type.

### Consolidate ContentHash
- Remove `ContentHash` from `crates/graph/src/types.rs` — re-export from `filescope_facts::types::ContentHash` instead, so there's one canonical source.

### Keep `is_test_file_path`
- Already duplicated in `crates/graph/src/reducer/builtins/test_classifier.rs` — make it `pub` (currently is). Old version in build.rs gets deleted.

## Migration details

### napi graph_api.rs
Currently uses `GraphBuilder::new().build(files, &resolver, &fs)` with `TypeScriptResolver`. The new builder takes `(files, root, &topology, &fs)` — needs a `WorkspaceTopology` instead of a `Resolve` impl. The napi code already has workspace topology available via `build_graph_inner`.

### integration-tests suite.rs
`build_repo_graph()` calls `GraphBuilder::new().build(files, &resolver, &fs)`. Same migration pattern — pass root + topology instead of resolver.

### GraphBuildResult
Keep the struct but move it from `build.rs` to `facts_pipeline.rs` (or a new `types` location). It's consumed by napi and integration-tests. The `parsed_files` field may need to stay for backward compat with `affected_test_cases()`.

## Verification
1. `cargo xtask verify` — all remaining tests pass
2. No references to `GraphBuilder` remain (grep)
3. `crates/graph/src/build.rs` and `hash.rs` no longer exist
