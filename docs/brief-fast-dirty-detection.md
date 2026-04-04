# Brief: Fast Dirty File Detection (R5)

## Problem

`compute_working_tree_dirty_files` in `crates/cli/src/graph_builder.rs` spawns two git subprocesses to detect working tree modifications:

1. `git diff --name-only HEAD` — files differing between working tree and HEAD
2. `git diff --name-only --cached HEAD` — files differing between index and HEAD

Each subprocess costs ~50-100ms to spawn and execute, totalling ~100-200ms.

## Root cause

The second subprocess is redundant. `git diff --name-only HEAD` already compares the working tree (including staged index changes) against HEAD. Every file reported by `--cached HEAD` is a subset of the files reported by the first command, because any staged change also differs from HEAD when viewed from the working tree perspective.

The two commands would produce different results only if a file were staged with one change and then modified again in the working tree to match HEAD — an edge case that does not affect cache correctness (the file would still be parsed fresh if it appears in either set).

## Fix

Remove the second `git diff --name-only --cached HEAD` subprocess call. The single `git diff --name-only HEAD` call already covers both staged and unstaged changes relative to HEAD, which is exactly the semantic needed for cache invalidation (any file that differs from HEAD must be re-parsed).

## Scope

- Modify: `crates/cli/src/graph_builder.rs` (`compute_working_tree_dirty_files`)
- No new crates, traits, or public API changes
- Expected savings: ~50-100ms (one fewer subprocess spawn)

## Out of scope

- Replacing the remaining subprocess with in-process gix status (future R5 phase 2)
- Deduplication of results (the caller uses `FxHashSet::remove`, so duplicates are harmless)
