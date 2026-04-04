# Brief: Single gix repo open (R4)

## Problem

During `build_graph_with_mode`, the gix repository is opened independently in multiple places:

1. **`compute_git_changed_paths()`** — opens gix to diff cached_rev vs HEAD trees (slow path only)
2. **`resolve_head_rev()`** — opens gix to get HEAD hash for cache flush

Each `gix::open()` costs ~30-50ms on large monorepos (reads `.git/config`, index, refs). When both fire, that is ~60-100ms of redundant I/O.

## Root cause

Each helper function (`compute_git_changed_paths`, `resolve_head_rev`) independently calls `gix::open(root)` because they were written as self-contained utilities with no shared state.

## Design fix

Open `gix::open(root)` once at the top of `compute_git_unchanged_set` (the only call site for `compute_git_changed_paths`) and reuse the handle for:

- HEAD rev resolution (replaces `resolve_head_rev`)
- Tree diff between cached_rev and HEAD (replaces `compute_git_changed_paths`)

The repo handle is also passed to `build_graph_with_mode`'s Phase 4 (cache flush) so that `resolve_head_rev` no longer needs its own open.

Concretely:

- `compute_git_unchanged_set` opens the repo and returns both the unchanged set AND the resolved HEAD rev
- `build_graph_with_mode` uses the returned HEAD rev for cache flush instead of calling `resolve_head_rev` separately
- `compute_git_changed_paths` takes a `&gix::Repository` parameter instead of opening its own
- `resolve_head_rev` is removed (inlined into the single-open flow)

## Scope

- Modify `crates/cli/src/graph_builder.rs` only
- All changes are internal (no public API changes)
- Existing integration tests must continue to pass

## Out of scope

- **Discovery layer** (`crates/discovery/src/git.rs`): `GitSourceDiscovery` also opens gix independently in `collect_tracked_files` and `compute_changed`. Threading a repo handle there would require changing the `SourceDiscovery` trait, which is too invasive for this optimization. This can be a future follow-up.
- **Working tree dirty file detection**: Uses `git` subprocess, not gix. Separate optimization (R5).

## Expected impact

Saves ~40-80ms by eliminating 1-2 redundant `gix::open()` calls.
