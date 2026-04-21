# Feature Brief — Commit-Based Iteration

GitHub issue: [#47](https://github.com/marginallyuseful/soll/issues/47)

## Problem

Today soll computes the affected set by diffing HEAD against a branch merge-base. This works, but is wasteful during iterative development: each run re-tests everything that changed since the branch diverged, even if most of those changes were already tested in a previous green run.

Developers working on a feature branch make many small commits. After each green test run, only the delta since that run should be tested — not the entire branch diff. When the previous run was red, the failed files should be carried forward alongside the new delta.

## Scope

### In scope

- **Test result store** in `crates/store/` — commit-keyed result files recording per-file pass/fail status
- **Iteration logic** in the integration layer (`crates/napi/`, `crates/jni/`) — the decision of "iterate from last result or fall back to merge-base"
- **Integration API** — new functions for finding iteration base and recording test results, exposed via napi/JNI bindings
- **Ancestor walk** for finding the nearest tested commit, reusing `GitOdb`

### Out of scope

- Changes to `soll affected` CLI — the CLI stays unaware of iteration state
- Test-level granularity — tracking is file-level, consistent with the graph model
- Garbage collection of old result files — files are small; pruning is a later concern
- Test runner orchestration — soll remains a passive state tracker, not a runner

## Design

### Test result store

A new storage layer for test outcomes, parallel to graph manifests.

- **Location:** `.git/soll/test-results/<commit-oid>.result`
- **Format:** zstd-compressed sorted entries, same approach as graph manifests
- **Crate:** `crates/store/` — new `TestResultStore` trait alongside `ManifestStore`
- **Sharing:** commit-keyed, shared across worktrees (same model as manifests)

Each result file contains:

| Field | Type | Description |
|-------|------|-------------|
| version | u8 | Format version (initially 1) |
| commit | OID | The commit these results were recorded at |
| timestamp | u64 | Unix milliseconds when the run completed |
| entries | sorted list | Per-file (git-root-relative path, pass/fail status) |

**Operations:**

- `write_result(commit, results)` — serialize and write a `.result` file
- `find_latest_result(head) -> Option<(commit, results)>` — walk HEAD's ancestors to find the nearest commit with a result file

The ancestor walk reuses `GitOdb` parent traversal, identical to tier-2 manifest resolution. The walk is bounded — if no result is found within a configurable depth (default: 100 commits), it stops and the caller falls back to merge-base.

### Iteration logic

The iteration logic lives in the integration layer (`crates/napi/`, `crates/jni/`), not in the graph or CLI crates. The integration already sits inside the test runner process and can observe outcomes directly.

**Before test run:**

1. Call `find_latest_result(head)` to find the nearest ancestor with a result file
2. If found:
   - Compute changed files as diff from the result's commit to HEAD (instead of merge-base)
   - If the previous result had failures: union the failed files into the changed set
   - Feed the combined changed set into the normal affected-set computation
3. If not found: fall back to merge-base behavior (no behavior change)

**After test run:**

1. Collect per-file pass/fail from the test runner
2. Call `write_result(head_commit, results)` to persist the result

**Key property:** on each green run the iteration base advances to the current commit, so subsequent runs only test what changed since. On a red run the base stays put and failures carry forward until they pass.

### Failure expansion

Previously-failed files are treated as synthetic "changed" inputs to `AffectedSet::compute_with_deps()`. The integration builds: `changed_files = (diff from result commit to HEAD) ∪ (files that failed in previous result)`. This combined set feeds into the normal BFS — no changes to the graph crate.

This means a previously-failed file and all its dependents are re-tested, and if a dependency was fixed in a newer commit both sides are covered.

### Integration API surface

New functions exposed via napi and JNI bindings:

**`find_iteration_base(repo_root, head_oid) -> Option<IterationState>`**

Walks ancestors, returns the result commit and failed files if found, `None` if no prior state.

```
IterationState {
  commit: string,          // OID of the result commit
  failed_files: string[],  // git-root-relative paths that failed
}
```

**`record_test_result(repo_root, commit_oid, results: Vec<(path, status)>)`**

Writes a `.result` file for the given commit.

The existing `affected()` function in napi/JNI does not change. The iteration logic wraps around it: the integration calls `find_iteration_base()`, adjusts the diff base and changed set, then calls the existing affected-set computation.

### Fallback behavior

When no prior result exists (fresh clone, new worktree, pruned state), the integration falls back to merge-base behavior. This makes commit-based iteration a transparent optimization layer — zero behavior change for first runs.
