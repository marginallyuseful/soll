# Brief: Remove test file classification from Rust core

## Motivation

The Rust core currently classifies files as "test files" via `TestClassifierReducer`, storing `is_test_file` on `FileNode` and maintaining a separate `test_files` set in `AffectedSet`. This couples the core graph engine to a Jest-specific concern. The classification should be owned by the Jest integration (TS), making the core simpler and the test pattern configurable without recompiling Rust.

## Scope

### Remove from Rust core

- `FileNode.is_test_file` field
- `TestClassifierReducer` enrichment reducer
- `AffectedSet.test_files` and `AffectedSet::affected_test_cases()`
- `AffectedTestCase` struct
- All NAPI test-classification APIs: `getAffectedTests()`, `getAffectedTestCases()`, `testFileCount`, `isTestFile`, `affectedTestFiles`, `testPattern`
- CLI `test_files` output field and `inspect.is_test_file`

### Add to Rust core

- `getFiles(): string[]` NAPI method returning all file paths in the graph

### Move to Jest integration

- `FileScoprConfig` gains `tests: string[]` (list of all test file paths, provided by caller)
- `getAffectedTests()` intersects affected files with the `tests` list
- Remove `testPattern`, `granularity`, symbol-granularity mode, `totalTestFileCount`
- Remove `symbol-granularity.ts`

## Non-goals

- Reimplementing symbol-granularity test selection in TypeScript
- Changing how the import graph or BFS affected-set computation works
