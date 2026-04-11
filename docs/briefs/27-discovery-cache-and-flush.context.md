# Brief 27 Context Dump — Discovery Cache + Process-Based Flush

## What this covers

Two optimizations that together would bring warm-run time from ~960ms to ~180ms on personio-web (70,799 files):

1. **Cached discovery** — persist the file list across runs, skip the ~787ms listing phase
2. **Process-based background flush** — spawn a child process to write cache files so the CLI exits immediately after printing output

## Current state (after brief 26, branch `cache-performance`)

### Benchmark numbers (personio-web, 70,799 files)

```
Warm cache, clean tree (optimized, graph cache hit):
  total=960ms  listing=787ms  topology=3ms  facts=0ms  resolve=0ms

Cold start:
  total=4,465ms  listing=1,193ms  topology=120ms  facts=2,051ms  resolve=249ms
```

The `listing` phase is now **82% of total time** on the warm path.

### Listing phase breakdown (from discovery agent analysis)

```
Git index read #1:    ~60ms   std::fs::read(.git/index) → Vec<u8>
Git index parse #1:   ~5-10ms Binary cursor parse → Vec<IndexEntry>
Tracked collection:   ~30ms   70K path allocations (BString→String→PathBuf)
Git index read #2:    ~60ms   DUPLICATE read inside collect_untracked_files()
Git index parse #2:   ~5-10ms DUPLICATE parse
Tracked set build:    ~10-20ms HashSet<PathBuf> from 70K paths
Untracked walk:       ~400ms  ignore::WalkBuilder parallel dirwalk + gitignore
Dedup + normalize:    ~30-50ms Path component iteration + string joins
Filtering:            ~10-20ms Extension/prefix checks
─────────────────────────────
Total:                ~650-800ms
```

**Main bottleneck**: The untracked file walk (~400ms) does a parallel filesystem walk with gitignore pattern matching. This is necessary to find files that are new/untracked in the working tree.

**Secondary**: Duplicate git index read (~120ms wasted).

### Key files for discovery

- `crates/discovery/src/git.rs` — `GitSourceDiscovery::discover()`, `discover_all()`, `collect_untracked_files()`
- `crates/discovery/src/types.rs` — `SourceSnapshot` type
- `crates/git-index/src/parse.rs` — `GitIndex::parse()`
- `crates/cli/src/graph_builder.rs` — `discover_sources()` call

### Discovery architecture

```
discover_sources(root, files_override, base_ref, mode)
  └─ GitSourceDiscovery::discover(root, options)
     └─ discover_all(root, options)           [DiscoveryMode::Auto on local]
        ├─ std::fs::read(.git/index)
        ├─ GitIndex::parse(&data)
        ├─ Tracked file collection (70K entries → Vec<PathBuf> + Vec<String>)
        ├─ collect_untracked_files(root)
        │   ├─ std::fs::read(.git/index) again  ← DUPLICATE
        │   ├─ GitIndex::parse again             ← DUPLICATE
        │   ├─ Build HashSet<PathBuf> from tracked
        │   └─ ignore::WalkBuilder::build_parallel() → stat every file/dir
        ├─ Dedup + path normalization
        └─ apply_filters (extension/exclude)
```

### SourceSnapshot type

```rust
pub struct SourceSnapshot {
    pub all_files: Vec<PathBuf>,           // absolute paths
    pub all_files_relative: Vec<String>,   // root-relative, forward-slash
    pub changed_files: Option<Vec<PathBuf>>,
    pub git_index: Option<GitIndex>,
    pub listing_ms: u64,
    pub diff_ms: u64,
}
```

### Existing (unused) caching mechanism

`GitSourceDiscovery` has a `CachedIndex` struct (lines 74-143 in git.rs) that caches the parsed index by mtime+size. **BUT**: it's only used by `discover_tracked()`, NOT by `discover_all()` which always re-reads. This is a low-hanging fix.

### The untracked walk problem

The `ignore` crate walk (`WalkBuilder::build_parallel()`) stats every file and directory in the working tree. For 70K tracked files + potentially many untracked files, this is inherently expensive. Options:

1. **Skip untracked detection entirely** when the working tree is clean (check `.git/index` mtime — if unchanged since last run, no new files were staged, so the tracked set is the full set). Only do the walk when the index changed.

2. **Cache the full file list** (tracked + untracked) with a validity key based on `.git/index` stat + working tree mtime. Invalidation: if `.git/index` mtime changed, re-run. If any directory mtime in the working tree is newer than the cache, re-walk.

3. **Use watchman/fsevents** for incremental file detection — future work, much more complex.

### 90% reduction strategy

**Target**: 787ms → ~80ms

**Approach**: Persist the full `SourceSnapshot` (minus `changed_files` and `git_index`) to `.filescope/cache.discovery`.

**Invalidation key**: `stat(.git/index)` — specifically `(mtime_sec, mtime_nsec, size)`. The git index file is updated on every `git add`, `git commit`, `git checkout`, `git merge`, `git rebase`, etc. If its stat hasn't changed, the tracked file set is identical.

**Untracked files**: More nuanced. Options:
- **Simple**: also cache untracked files. Invalidate the whole thing if `.git/index` changed. This misses newly created untracked files if no git operation happened. Acceptable for the common case (developer edits existing files, runs filescope).
- **Better**: check a small set of directory mtimes (workspace root, top-level dirs) to detect new files. If any dir mtime is newer than the cache, re-walk.
- **Best**: stat the `.git/index` for tracked set, and use a fast `readdir` scan (not full walk) to detect new untracked files by checking if the number of entries in key directories changed.

**Load path**:
1. `stat(.git/index)` → 1 syscall
2. Compare against stored stat in cache
3. If match → read cached file list from `.filescope/cache.discovery` → done (~5ms)
4. If mismatch → full discovery as today

**Estimated savings**: ~700ms on the warm path (787ms → ~80ms for cache overhead).

---

## Process-based background flush

### Current state

Brief 26 implemented background flush via `std::thread::spawn`. The thread is now joined after CLI output is printed (`wait_for_flush()`), so caches ARE persisted. But the user still waits for the flush before the process exits.

### The problem

The flush takes ~150ms (disk I/O: write 6 cache files + fsync). The user sees output immediately but the shell prompt doesn't return until the flush completes.

### Proposed approach: fork-exec a flusher subprocess

After printing output:
1. Serialize all pending cache data to a temp file (one atomic write)
2. Spawn `Command::new(current_exe()).arg("--internal-flush-cache").arg(temp_path)`
3. Parent process exits immediately (shell prompt returns)
4. Child process reads temp file, writes individual cache files, removes temp file

### Implementation details

**CLI flag**: `--internal-flush-cache <path>` — hidden subcommand, not user-facing. Reads serialized cache data from `path`, writes individual cache files, exits.

**Serialization format**: postcard of a struct containing all pending cache data:
```rust
struct FlushPayload {
    cache_dir: PathBuf,
    oid_pairs: Vec<(String, [u8; 20])>,
    resolution_cache: Option<ResolutionCacheFile>,
    graph_cache: Option<GraphCacheFile>,
    extension_index_cache: Option<ExtensionIndexCacheFile>,
    topology_cache: Option<TopologyCacheFile>,
    facts_entries: Vec<CachedFileFact>,  // pending facts
    head_rev: Option<String>,
    interner_strings: Vec<String>,       // for v2 format
}
```

**Temp file location**: `<cache_dir>/.flush-pending` or a system temp dir.

**Error handling**: If the child process fails, next run starts cold. Best-effort.

**Process lifecycle**: The child is spawned with `stdout`/`stderr` redirected to `/dev/null`. It's a fire-and-forget process. If it crashes, no user-visible error.

### Why not fork()?

Rust's `std::process::Command` is safe in multi-threaded programs. `fork()` is not — it can deadlock if another thread holds a mutex at fork time. Since rayon spawns thread pools, fork() is unsafe here.

### Expected savings

~150ms removed from the user-perceived latency. The serialization to temp file adds ~50ms of main-thread work, but the disk flush (the slow part) happens after the parent exits.

**Net effect on personio-web warm path**: 960ms → ~810ms (with current implementation that joins), or ~810ms → ~660ms if combined with discovery cache.

---

## Combined projected impact

| Optimization | Before | After | Savings |
|---|---|---|---|
| Brief 26 (done) | 2,280ms | 960ms | -1,320ms |
| Discovery cache (brief 27) | 960ms | ~260ms | ~700ms |
| Process-based flush | ~260ms | ~180ms | ~80ms |
| **Total** | **2,280ms** | **~180ms** | **~2,100ms (92%)** |

---

## Files changed in brief 26 (for context)

All work is on branch `cache-performance` in worktree `.claude/worktrees/cache-perf`, based on `resolution-graph-cache`.

```
15 commits:
6168a1a fix(cli): join background cache flush before process exit
b121bf7 perf(cli): move cache flush to background thread
9863b95 perf(cli): replace O(n log n) sorted hash with order_independent_hash
19671b7 perf(cache): skip graph cache write on dirty working trees
8ba6ae7 perf(cli): gate graph cache on O(1) has_oid_changes() check
abfe7c0 feat(cache): CACHE-010 TopologyDependent reducer assignments + invalidation
8eaaa81 perf(graph-builder): persist WorkspaceTopology to skip ~107ms discovery
62919e5 perf(ext-index): persist ExtensionIndex to cache.ext-index
de17f21 feat(cli): add order-independent file set hash utility
ee16df5 perf(facts): wire persisted interner through pipeline
3257081 feat(store): implement cache format v2 with string table + compact entries
cc3cb54 feat(store): add compact cache entry types for v2 format
ae4ad1d feat(cache): serde on WorkspaceTopology + TopologyDependent scope variant
71689be feat(core): make Interner::from_parts pub, add into_parts + ConcurrentInterner::from_interner
9fe5299 feat(git-index): add CacheValidator::has_oid_changes() for O(1) cache gating
```

Dependency chain: brief 25 (`resolution-graph-cache`) → brief 26 (`cache-performance`) → brief 27 (this).

## Benchmark script

The benchmark script is at `scripts/bench-cache-perf.ts` but the one that actually works is the bash script approach used in this session. The key commands:

```bash
# Build both binaries
cd .claude/worktrees/res-graph-cache && cargo build --release -p filescope-cli
cd .claude/worktrees/cache-perf && cargo build --release -p filescope-cli

# Run single benchmark
(cd /path/to/repo && /path/to/filescope affected) | python3 -c "import sys,json; ..."

# Lockfile change scenario
filescope affected --lockfile-old /path/old/pnpm-lock.yaml --lockfile-new /path/new/pnpm-lock.yaml
# NOTE: filenames must be exactly "pnpm-lock.yaml" — parser dispatches by filename

# Clear cache between runs
rm -f /path/to/repo/.filescope/cache.*
```
