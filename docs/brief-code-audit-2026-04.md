# Brief: Code Audit — April 2026

## Context

Full static analysis and manual review of all Rust crates and TypeScript packages.
Found 19 issues across 7 crates and 2 packages, ranging from logic bugs to
consistency problems and missing error handling.

## Decisions

| # | Question | Decision |
|---|----------|----------|
| 1 | Fix everything in one plan? | Yes — group into batches by crate/area, one task per batch |
| 2 | How to handle `flush()` panics? | Return `Result`; callers already ignore flush failures in CLI |
| 3 | Interner `resolve()` — `Option` or keep panic? | Add bounds-checked `get()` method; keep `resolve()` with `expect()` for internal hot path |
| 4 | Graph `Skip` arm — remove or collapse? | Collapse into `Unresolved` arm with `\|` pattern match |
| 5 | `__tests__` matching — segment-aware? | Match `/__tests__/` (with slashes) to avoid false positives |
| 6 | Jest error handling — graceful fallback? | Wrap git calls in try-catch; fall back to running all tests |

## Scope

### Batch 1 — CLI strict flag + xtask tautology (trivial fixes)
- `crates/cli/src/main.rs:221-224` — non-strict should exit 0
- `crates/xtask/src/check_repo.rs:360` — remove canceling arithmetic

### Batch 2 — Core interner safety
- `crates/core/src/interner.rs` — add `get()` returning `Option`, debug_assert on u32 overflow, reduce clones

### Batch 3 — Graph pipeline + algorithm safety
- `crates/graph/src/reducer/pipeline.rs:240-261` — collapse `Skip | Unresolved` arms
- `crates/graph/src/cycles.rs:104,110,120` — `unwrap()` → `expect()` with invariant messages
- `crates/graph/src/reducer/builtins/test_classifier.rs:58` — segment-aware `__tests__` match

### Batch 4 — Store flush error handling
- `crates/store/src/flat_file.rs:246-291` — `flush()` returns `Result`, replace `expect()` with `?`

### Batch 5 — Resolver error code
- `crates/resolver/src/tsconfig.rs:161` — add `MalformedTsconfig` error code

### Batch 6 — NAPI consistency
- `crates/napi/src/graph_api.rs` — consistent Mutex error handling, populate diagnostics
- `crates/napi/src/conversions.rs:90` — use `Display` instead of `Debug` for diagnostic code

### Batch 7 — TypeScript / Jest fixes
- `packages/jest/src/sequencer.ts` — try-catch around git calls
- `packages/jest/src/watch-plugin.ts` — try-catch around git calls
- `packages/jest/package.json` — fix indentation, version alignment
- `packages/tsc-oracle/src/index.ts` — bounds-check arg parser
