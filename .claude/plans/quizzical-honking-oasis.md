# Plan: Move test file classification from Rust core to Jest integration

## Context

The Rust core currently classifies files as "test files" via `TestClassifierReducer`, storing `is_test_file` on `FileNode` and maintaining a separate `test_files` set in `AffectedSet`. This couples the core graph engine to a Jest-specific concern. The classification should be owned by the Jest integration (TS), making the core simpler and the test pattern configurable without recompiling Rust.

## Design decisions

1. **`FileNode.is_test_file`** — removed entirely from the struct
2. **`AffectedSet.test_files`** — removed; `AffectedSet` returns only `files`
3. **`AffectedSet::affected_test_cases()`** — remove
4. **`TestClassifierReducer`** — deleted, removed from pipeline
5. **NAPI `getAffectedTests()`** — removed; jest integration filters `getAffectedFiles()` by tests list
6. **NAPI `getAffectedTestCases()`** — removed
7. **NAPI adds `getFiles(): string[]`** — returns all file paths in the graph (replaces `testFileCount` for auto-discovery mode)
8. **CLI `test_files` and `inspect.is_test_file`** — removed (breaking change for CLI consumers)
9. **`JsAffectedFile.is_test_file`**, **`JsGraphResult.test_file_count`**, **`JsAffectedResult.affected_test_files`**, **`JsGraphOptions.test_pattern`** — all removed
10. **`BuildGraphInput.test_pattern`** — removed

## Task list

### Task 1: Remove `is_test_file` from `FileNode` and delete `TestClassifierReducer`

**Files to modify:**
- `crates/graph/src/types.rs` — remove `is_test_file` field and update docstring
- `crates/graph/src/base_build.rs` — remove `is_test_file: false` from node construction
- `crates/graph/src/reducer/builtins/test_classifier.rs` — **delete file**
- `crates/graph/src/reducer/builtins/mod.rs` — remove `pub mod test_classifier;`
- `crates/graph/src/facts_pipeline.rs` — remove `TestClassifierReducer` import (line 43) and `.add_enrichment_reducer(TestClassifierReducer::new())` (line 187)

**Graph test files to update (remove `is_test_file` from `FileNode` construction):**
- `crates/graph/tests/affected_tests.rs` — remove `is_test: bool` param from `add_node()`, remove from all call sites
- `crates/graph/tests/affected_test_case_tests.rs` — same
- `crates/graph/tests/barrel_affected_tests.rs`
- `crates/graph/tests/root_relative_pipeline_tests.rs`
- `crates/graph/tests/facts_pipeline_tests.rs`
- `crates/graph/tests/pipeline_tests.rs`
- `crates/graph/tests/base_build_tests.rs`
- `crates/graph/tests/types_tests.rs`
- `crates/graph/tests/property_tests.rs`
- `crates/graph/tests/external_edge_tests.rs`
- `crates/graph/tests/cycle_tests.rs`
- `crates/graph/tests/affected_with_deps_tests.rs`
- `crates/graph/tests/reexport_types_tests.rs`

### Task 2: Remove `test_files` and `affected_test_cases` from `AffectedSet`

**Files to modify:**
- `crates/graph/src/affected.rs`:
  - Remove `test_files: HashSet<FileId>` field
  - Remove `test_files()` accessor
  - Remove partitioning in `compute()` (lines 194-205)
  - Remove `affected_test_cases()` method entirely
  - Remove `AffectedTestCase` struct

**Test files to update:**
- `crates/graph/tests/affected_tests.rs` — remove tests `affected_set_test_files_filtered` and `affected_set_only_test_changed`; remove `test_files()` assertions from `affected_set_empty_changed_set`
- `crates/graph/tests/affected_test_case_tests.rs` — **delete file**

### Task 3: Update NAPI layer

**Files to modify:**
- `crates/napi/src/conversions.rs`:
  - Remove `is_test_file` from `JsAffectedFile`
  - Remove `test_file_count` from `JsGraphResult`
  - Remove `affected_test_files` from `JsAffectedResult`
  - Remove `test_pattern` from `JsGraphOptions`
- `crates/napi/src/graph_api.rs`:
  - Remove `test_pattern` from `BuildGraphInput`
  - Remove `test_file_count` computation in `build()`
  - Simplify `get_affected_files()` — remove `is_test_file`, remove `affected_test_files`
  - **Remove** `get_affected_tests()` method entirely
  - **Remove** `get_affected_test_cases()` method entirely
  - **Add** `get_files()` method returning all file paths in the graph
  - Update `#[napi]` `FileScope` wrapper accordingly

**NAPI test files to update:**
- `crates/napi/tests/graph_api_tests.rs` — remove `test_pattern: None` from `BuildGraphInput`; delete `napi_build_graph_test_file_count_*` tests
- `crates/napi/tests/affected_api_tests.rs` — remove `test_pattern: None`; delete `napi_affected_test_files_separated` and `napi_affected_get_affected_tests_returns_only_test_files`; remove `affected_test_files` and `is_test_file` assertions; delete `get_affected_test_cases` tests
- `crates/napi/tests/conversion_tests.rs` — remove `is_test_file` from `JsAffectedFile` construction; remove `test_file_count` from `JsGraphResult` construction

### Task 4: Update CLI

**Files to modify:**
- `crates/cli/src/affected.rs` — remove `test_files: Vec<String>` from `AffectedData`
- `crates/cli/src/main.rs` — remove `affected.test_files()` usage (lines 375-381); remove `test_files` from `AffectedData` construction
- `crates/cli/src/inspect.rs` — remove `is_test_file` from `InspectData`; remove usage at lines 146, 205

**CLI test files to update:**
- `crates/cli/tests/affected_cli_tests.rs` — remove `affected_cli_test_file_appears_in_test_files_subset` test; remove `test_files` from `AffectedData` construction in serialization tests; remove `testFiles` key assertions
- `crates/cli/tests/inspect_cli_tests.rs` — delete `inspect_cli_is_test_file_false_for_non_test` and `inspect_cli_is_test_file_true_for_test_file` tests
- `crates/cli/tests/lockfile_cli_tests.rs` — remove `is_test_file: false` from `FileNode` construction
- `crates/cli/tests/explain_tests.rs` — remove `is_test_file` from `FileNode` construction if present

### Task 5: Update TypeScript type definitions and Jest integration

**Files to modify:**
- `crates/napi/index.d.ts`:
  - Remove `testPattern` from `GraphOptions`
  - Remove `isTestFile` from `AffectedFile`
  - Remove `testFileCount` from `GraphResult`
  - Remove `affectedTestFiles` from `AffectedResult`
  - Remove `getAffectedTests()` from `FileScope`
  - Remove `getAffectedTestCases()` from `FileScope`
  - Add `getFiles(): string[]` to `FileScope`

- `packages/jest/src/index.ts`:
  - Replace `testPattern` config with `tests: string[]` (list of all test file paths)
  - Remove `granularity` config and symbol-granularity mode
  - Remove `AffectedTestCase` type
  - Remove `totalTestFileCount` computation entirely
  - Remove `testNamePattern` and `affectedTestCases` from `AffectedTestResult`
  - New logic: get affected files from native, intersect with `tests` list

  ```ts
  export function getAffectedTests(config: FileScoprConfig): AffectedTestResult {
    const path = require("path");
    const { computeAffectedFileResult } = require("./file-granularity");
    const { FileScope } = require("@file-scopr/native");

    const include = config.include ?? [];
    const scope = new FileScope({ root: config.root, include });

    const result = scope.getAffectedFiles(config.changedFiles);
    const affectedPaths = new Set(
      result.affectedFiles.map((f: { path: string }) =>
        path.resolve(config.root, f.path)
      )
    );

    const affectedTestFiles = config.tests.filter((t) => affectedPaths.has(t));
    const skipped = config.tests.length - affectedTestFiles.length;

    return computeAffectedFileResult({ affectedTestFiles, totalTestFileCount: config.tests.length });
  }
  ```

- `packages/jest/src/__tests__/index.test.ts` — rewrite mocks:
  - Remove `mockGetAffectedTests` and `mockGetAffectedTestCases`, add `mockGetAffectedFiles`
  - Update `mockGraph` to remove `testFileCount`
  - Rewrite all assertions to match new flow (tests list filtering instead of native test classification)

- `packages/jest/src/__tests__/native-smoke.test.ts` — remove `getAffectedTests` shape test; remove `getAffectedTestCases` references; add `getFiles` shape test

- `packages/jest/src/symbol-granularity.ts` — **delete file** (symbol-granularity mode removed)

- `packages/jest/src/file-granularity.ts` — remove `totalTestFileCount` from `FileGranularityInput` and `computeAffectedFileResult`; remove `skipped` computation (caller provides it)

- `packages/jest/src/__tests__/watch-plugin.test.ts` — no change needed (mocks `getAffectedTests` from `../index`, which still exists)

- `packages/jest/src/__tests__/sequencer.test.ts` — no change needed (same reason)

- OSS tests (`packages/jest/src/__tests__/oss/`) — no change needed (call `getAffectedTests` from `../index`, which still exists with the same TS-level API)

## Verification

```bash
# After each task, run:
cargo xtask verify

# After task 5 (TS changes), also run:
pnpm --filter @file-scopr/native build
pnpm --filter @file-scopr/jest test
```
