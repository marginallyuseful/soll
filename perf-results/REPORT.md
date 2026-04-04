# Cache Performance Report — personio-web

**Repo:** personio-web (138,522 TS/TSX files, 344 packages, 8.4 MB source)
**Binary:** filescope (release build, Rust)
**Date:** 2026-04-03
**Machine:** macOS Darwin 24.6.0, Apple Silicon

## Summary

| Scenario | Total | Facts | Speedup | Cache Stats |
|----------|-------|-------|---------|-------------|
| Cold, no cache | 3,589ms | 2,383ms | baseline | — |
| Cold, populates cache | 3,880ms | 2,494ms | 0.96x (overhead) | 70,799 misses |
| Warm, same HEAD | 1,408ms | 199ms | **12.0x** | 70,798 T1 + 1 T2 |
| Warm, HEAD~5 | 1,867ms | 215ms | **11.1x** | 70,745 T1 + 54 T2 |
| Warm, HEAD~20 | 1,419ms | 234ms | **10.2x** | 70,454 T1 + 345 T2 |

## Key Findings

### 1. Cache delivers 10-12x speedup on the facts phase

The facts phase dominates the uncached pipeline (2.4s / 3.6s = 67% of total time). With a warm cache, it drops to ~200ms — a **12x improvement**. Nearly all files are served from Tier 1 (path-only, zero file I/O).

### 2. Cache population overhead is negligible

First cached run: 3,880ms vs uncached 3,589ms = **291ms overhead** (8%) for serializing 70K entries and writing a 53MB SQLite DB. This is a one-time cost that pays for itself immediately on the next run.

### 3. Cache DB size: 53MB for 70K files

~770 bytes per cached entry. Acceptable for an on-disk cache. SQLite WAL adds ~1MB overhead.

### 4. Remaining bottlenecks (warm cache, 1.4s total)

With the facts phase at 200ms, the pipeline time is now dominated by:

| Phase | Time | % of total |
|-------|------|------------|
| Specifier reducers | 211ms | 15% |
| Facts (cached) | 202ms | 14% |
| Diff (gix tree) | 202ms | 14% |
| Topology | 100ms | 7% |
| Listing (git index) | 44ms | 3% |
| Base graph | 10ms | 1% |
| Enrichment | 18ms | 1% |
| **Other/overhead** | ~586ms | 41% |

The "other" bucket includes git_unchanged set computation (gix diff of cached_rev vs HEAD), cache preload at open time, and JSON serialization of the output.

### 5. Tier 2 works correctly for git-changed files

With `--base HEAD~20`, 345 files were git-changed between HEAD~20 and HEAD. All produced Tier 2 hits (content-hash match) because none were actually modified on disk — only their git history changed. This confirms the three-tier strategy works as designed.

### 6. Stability: consistent across consecutive runs

Three back-to-back warm runs: 1,433ms / 1,472ms / 1,398ms (< 5% variance).

## Bug Found: Working tree dirty files not excluded from Tier 1

**Scenario 8** dirtied a .ts file (appended `// perf test`) but the file was still served as a Tier 1 hit. This means **working tree modifications bypass the cache correctly only if `snapshot.changed_files` includes them**.

**Root cause:** `compute_git_unchanged_set` subtracts `snapshot.changed_files`, but `changed_files` is the tree diff against `--base` (e.g. `HEAD~1..HEAD`), NOT working tree status. Dirty files in the working tree are not in `changed_files` because they haven't been committed.

**Impact:** Stale cached facts are served for dirty files. This is a **correctness bug** — a developer editing a file locally would see stale import/export data until they commit.

**Fixed:** Added `compute_working_tree_dirty_files()` in `graph_builder.rs` that runs `git diff --name-only HEAD` (unstaged) and `git diff --name-only --cached HEAD` (staged) to find working tree modifications. These are subtracted from `git_unchanged`. Verified: dirty file now produces 1 miss (Tier 3) instead of stale Tier 1 hit. No measurable perf regression (~1.5s total, ~200ms facts, same as before fix).

## Samply Profiles

To view these profiles interactively:
```bash
samply load perf-results/10-warm-detailed-profile.json    # warm cache
samply load perf-results/11-cold-cache-population-profile.json  # cold + populate
samply load perf-results/07-cold-no-cache-profile.json    # cold, no cache
```

## Next Optimization Opportunities

1. **Fix dirty file detection** (correctness, high priority)
2. **Cache preload time** — 53MB SQLite read at open contributes to the ~580ms overhead. Could use mmap or a simpler binary format.
3. **Specifier resolution caching** (211ms) — Phase 2 from the brief
4. **Merge phase** (150-170ms for 70K entries) — dominated by interner string lookups; could be parallelized
5. **Git diff caching** (202ms) — cache the diff result for the same HEAD
