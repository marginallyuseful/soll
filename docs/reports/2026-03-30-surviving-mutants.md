# Surviving Mutants — 2026-03-30

Post-plan report from `cargo xtask verify --post-plan` run after `vfs-abstraction` plan.
**None of these mutants were introduced by the VFS work.** All are pre-existing gaps.

Total: 73 surviving mutants across 8 crates.

---

## Summary by crate

| Crate | Count | Assessment |
|-------|-------|------------|
| `xtask/check_repo` | 37 | Gaps — xtask verification helpers lack unit tests |
| `parser/typescript` | 17 | Gaps — parser edge-case branches under-covered |
| `graph/types` (sha256) | 3 | Gaps — no known-answer SHA-256 test |
| `graph/build` | 3 | Gaps — re-export and test-file-path logic |
| `graph/cycles` | 2 | **Equivalences** — see below |
| `napi/graph_api` | 2 | Gaps — napi return values not tested |
| `core/interner` | 1 | Gap — lookup return value not asserted |
| `resolver/extension_probing` | 1 | Gap — probe result not asserted |
| `resolver/types` | 1 | Gap — exports map subpath guard |
| `xtask/main` | 1 | Equivalence — `main()` side-effect only |

---

## Equivalences (safe to ignore)

### `crates/graph/src/cycles.rs:105` and `:111` — `replace < with <=`

```rust
// line 105
if w_low < *v_low { *v_low = w_low; }
// line 111
if w_idx < *v_low { *v_low = w_idx; }
```

Changing `<` to `<=` is a no-op: when the values are equal, assigning the same value produces identical state. Tarjan's algorithm is correct with either operator. No test can distinguish them.

### `crates/xtask/src/main.rs:40` — `replace main with ()`

`main()` is an entry point with no return value. Mutating it to `()` produces the same observable output. Not killable by unit tests.

---

## Real gaps

### `crates/core/src/interner.rs:62` — `lookup` returns `None`

`Interner::lookup` is never called and its return value never asserted in tests. Add a round-trip test: intern a string, call `lookup` on the same string, assert `Some`.

### `crates/graph/src/build.rs` (3 mutants)

- **`:93:70` — `== → !=` in `GraphBuilder::build`**: A condition controlling which files get processed is inverted — no test catches it because the affected branch path isn't exercised separately.
- **`:125:21` — delete re-export match arm**: `ReExportNamed | ReExportWildcard | ReExportNamespace` arms in `build` are deleted without failing a test. The integration tests cover happy paths but no unit test isolates this branch.
- **`:191:9` — `|| → &&` in `is_test_file_path`**: Test file detection logic inverted. A file that should be classified as a test file is not (or vice versa) without detection.

### `crates/graph/src/types.rs` — sha256 XOR→OR (3 mutants)

Lines 198 and 205: `^` (XOR) replaced with `|` (OR) in the SHA-256 compression function. XOR is the correct operator per the SHA-256 spec. These survive because no test verifies a content hash against a known expected value. Add a test with a fixed input and expected SHA-256 output.

### `crates/napi/src/graph_api.rs` (2 mutants)

`get_affected_test_cases_inner` and `get_affected_test_cases` replaced with `vec![]`/`Ok(vec![])`. The napi integration tests don't assert non-empty affected sets in all paths.

### `crates/parser/src/typescript.rs` (17 mutants)

Spread across: `extract_import_statement`, `strip_quotes`, `extract_named_imports`, `extract_export_statement`, `extract_export_clause`, `extract_test_cases_recursive`, `try_extract_and_recurse_test_call`, `find_symbols_in_call`.

Common pattern: boolean conditions combining node kind checks (`||`/`&&` on tree-sitter node type strings) or quote character checks are mutated but not caught because tests don't exercise the specific node type combinations that would expose the difference.

### `crates/resolver/src/extension_probing.rs:78` — `== → !=` in `probe_extensions`

The condition that determines whether a probed path matches is inverted. Tests pass because they only check that a resolved path is returned, not that the *correct* path among candidates is returned.

### `crates/resolver/src/types.rs:206` — `subpath == "." → true` in `resolve_exports_value`

The match guard on the `"."` subpath is made unconditional. No test exercises a non-`"."` subpath through this code path.

### `crates/xtask/src/check_repo.rs` (37 mutants)

`check_repo` helpers (`name_from_url`, `extract_filescope_edges`, `extract_filescope_affected`, `strip_root`, `workspace_root`, `run_oracle`, `compare_edges`, `compare_affected`) are heavily mutated. These are internal verification helpers for the xtask oracle; they have no unit tests of their own and are only exercised end-to-end when the oracle runs against a real repo. The high count reflects the lack of isolated unit tests for the comparison logic.

---

## Recommended next steps

Priority order:

1. **sha256 known-answer test** — easy, high value, catches 3 mutants.
2. **`interner::lookup` round-trip test** — trivial.
3. **`graph::build` unit tests** — isolate `is_test_file_path` and re-export branch.
4. **`resolver::extension_probing` assertion** — assert the specific resolved path, not just that a path was returned.
5. **`parser::typescript` node-type edge cases** — add tests for multi-kind `||` branches (type-only imports, aliased exports, etc.).
6. **`xtask::check_repo` unit tests** — mock the oracle output and test `compare_edges`/`compare_affected` logic directly.
7. **`napi` integration** — assert non-empty results in at least one affected-set test.
