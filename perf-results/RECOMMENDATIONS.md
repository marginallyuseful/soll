# Cache Performance Optimization Recommendations

**Target:** Sub-50ms facts phase on warm cache (currently ~200ms)
**Repo:** personio-web — 70,799 cacheable files, 53MB cache DB

## Current warm-cache cost breakdown

```
Total: ~1500-2000ms (variable due to gix diff)

Facts phase: ~200ms
  Parallel (rayon):  ~60ms  — 70K × (HashMap lookup + postcard deserialize + from_cached local intern)
  Merge (sequential): ~155ms — 70K × (resolve local interner + intern into shared interner)

Other phases:
  Diff (gix tree):      200-640ms (!!!)
  Overhead/unaccounted: ~600-800ms (cache preload, git status, HashSet construction, JSON output)
  Specifier reducers:   ~210ms
  Topology:             ~100ms
  Listing (git index):  ~50ms
  Enrichment:           ~18ms
  Base graph:           ~10ms
```

## R1: Eliminate double-interning for cache hits (facts → sub-50ms)

**Problem:** For Tier 1 cache hits, every file goes through TWO interning passes:
1. **Parallel phase**: `from_cached(&cached, &mut local_interner)` — interns all strings into a per-thread local interner
2. **Merge phase**: `remap_fact(&mut fact, &local_interner, &mut shared_interner)` — resolves each local InternId back to its string, then re-interns into the shared interner

This is 70K files × ~60 strings × 2 HashMap lookups = ~8.4M HashMap operations.

**Fix:** For cache hits, skip the local interner entirely. Return the raw `CachedFileFact` from the parallel phase and intern directly into the shared interner during the merge phase:

```rust
// Current (parallel phase):
let fact = from_cached(&cached, &mut local_interner); // intern into local
// ... later in merge:
remap_fact(&mut fact, &local_interner, shared_interner); // re-intern into shared

// Proposed (parallel phase):
return CachedFileFact directly (no interning at all)
// ... later in merge:
let fact = from_cached(&cached, shared_interner); // intern once into shared
```

**Expected impact:** Parallel phase drops from ~60ms to ~30ms (just HashMap + postcard, no interning). Merge phase for cache hits drops from ~155ms to ~80ms (one intern pass instead of resolve+intern). **Total: ~110ms → ~50ms.**

The merge phase is sequential because the shared interner is `&mut`, but each intern call is ~40ns (HashMap lookup + possible insert), and with deduplication (many files share the same import specifiers), the actual number of unique strings is much less than 70K × 60.

**Implementation:** Change `ExtractResult` to carry `Either<FileFact, CachedFileFact>`. In the merge loop, dispatch: cache hit → `from_cached` directly into shared interner; cache miss → `remap_fact` as before.

## R2: Skip gix diff when cached_rev == HEAD (diff → 0ms in common case)

**Problem:** `compute_git_changed_paths` runs a full gix tree diff between cached_rev and HEAD on every run. When the developer hasn't committed anything (most common case: edit → run → edit → run), cached_rev already equals HEAD. The diff result is empty, but gix still opens the repo, resolves both refs, and walks both trees. This takes 200-640ms.

**Fix:** Before calling `compute_git_changed_paths`, compare cached_rev with `resolve_head_rev()`. If they're equal, the tree diff is empty — return all files as unchanged immediately.

```rust
let head_rev = resolve_head_rev(root);
if head_rev.as_deref() == Some(cached_rev.as_str()) {
    // Trees are identical — no files changed in git since last cache.
    // All files go to Tier 1 (still need to subtract dirty working-tree files).
    let mut unchanged = all_files_as_set;
    subtract_dirty_files(&mut unchanged);
    return Some(unchanged);
}
// Otherwise: full gix tree diff
```

**Expected impact:** Saves 200-640ms on every run where HEAD hasn't moved. This is the most common developer workflow (edit files, run filescope, repeat).

## R3: SQLite mmap for faster preload (~200ms → ~50ms)

**Problem:** The 53MB cache DB is read via SQLite's `read()` syscalls during preload. This contributes ~200-400ms to the "overhead" bucket.

**Fix:** Add `PRAGMA mmap_size=1073741824;` (1GB) to the SQLite connection setup. This tells SQLite to memory-map the DB file instead of doing read() syscalls. On macOS with unified memory, this is significantly faster for sequential bulk reads because the kernel handles page faults asynchronously.

```rust
conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA mmap_size=1073741824;")
```

**Alternative:** Pre-allocate the HashMap with known capacity:
```rust
let count: usize = conn.query_row("SELECT count(*) FROM facts_cache", [], |r| r.get(0))?;
let mut entries = HashMap::with_capacity(count);
```

**Expected impact:** mmap saves ~100-200ms. Pre-allocation saves ~20ms (avoids rehashing).

## R4: Single gix repo open (saves ~100-200ms overhead)

**Problem:** The gix repo is opened independently in:
1. `compute_git_changed_paths()` — for cache rev diff
2. `resolve_head_rev()` — for current HEAD
3. `discover_sources()` → `GitSourceDiscovery` — for file listing + base_ref diff
4. `compute_working_tree_dirty_files()` — subprocess `git diff` (separate issue)

Each `gix::open()` takes ~30-50ms (reads .git/config, index, refs).

**Fix:** Open the gix repo once at the top of `build_graph_with_mode` and pass the handle down. Alternatively, cache the repo handle in a lazy static for the duration of the process.

**Expected impact:** Saves 2-3 redundant opens × ~40ms = ~80-120ms.

## R5: Replace git subprocess for dirty file detection

**Problem:** `compute_working_tree_dirty_files` spawns `git diff --name-only HEAD` and `git diff --name-only --cached HEAD` as subprocesses. Each subprocess takes ~50-100ms to spawn and execute.

**Fix:** Use gix's status API or index comparison to detect dirty files in-process. The `gix-status` crate can diff the working tree against HEAD without spawning a subprocess.

Alternatively, if the gix status API is too complex, at least combine the two subprocess calls into one: `git diff --name-only HEAD` already includes both staged and unstaged changes when comparing working tree to HEAD.

**Expected impact:** Saves ~50-150ms by eliminating subprocess spawning.

## R6: Specifier resolver caching (saves ~210ms)

**Problem:** `ExtensionProbeReducer` (142ms) and `WorkspaceReducer` (65ms) run on every invocation, re-resolving all import specifiers even for unchanged files.

**Fix:** Cache specifier resolution results. Since resolution depends on the importing file's content AND the target file's existence, the cache key would be `(specifier_string, from_file_content_hash)`. On cache hit, skip the filesystem probing. This is Phase 2 from the brief.

**Expected impact:** ~200ms → ~20ms for warm cache (most resolutions are stable).

## Validated results: R2 + R3 implemented

R2 (skip same-HEAD diff via fast subprocess) and R3 (mmap + pre-alloc) were implemented and measured:

```
Before R2+R3: total=1400-2000ms (variable), diff spikes to 640ms
After R2+R3:  total=1330ms (stable), diff=200ms (now always the discovery --base diff, not cache)

Cache preload overhead: ~205ms (measured as: warm_overhead - no_cache_overhead = 595 - 390)
```

R2 eliminated the 640ms spike (cache gix tree diff for same-HEAD). The overhead gap (205ms) is the cache preload I/O for 53MB.

## Remaining impact estimates

| Optimization | Current | After | Savings |
|-------------|---------|-------|---------|
| R1: No double-intern | 200ms (facts) | ~50ms | ~150ms |
| R4: Single gix open | ~80ms (in overhead) | ~40ms | ~40ms |
| R5: In-process dirty check | ~100ms (in overhead) | ~10ms | ~90ms |
| R6: Resolver cache | 210ms | ~20ms | ~190ms |
| **Total remaining** | **~1330ms** | **~860ms** | **~470ms** |

R1 is the path to sub-50ms facts. R4-R6 would bring total runtime under 900ms.

## Priority order

1. **R1** (no double-intern) — moderate complexity, gets facts under 50ms
2. **R4** (single repo open) — moderate refactor
3. **R5** (in-process dirty check) — moderate, depends on gix-status API stability
4. **R6** (resolver cache) — larger feature, separate plan
5. ~~R2~~ (done) — skip same-HEAD diff via fast subprocess
6. ~~R3~~ (done) — mmap + pre-alloc for SQLite preload

## R7: Replace SQLite with a flat binary cache file

### The mismatch

Our access pattern:
- **Open**: load 100% of entries into memory (always)
- **Read**: in-memory HashMap lookups (SQLite not involved after open)
- **Write**: batch new entries, flush once at end
- **Never**: partial reads, range queries, concurrent writers, SQL queries

What SQLite provides that we don't use: SQL engine, B-tree indexes, row-level ACID, concurrent write support, partial reads. We're paying 14MB storage overhead (53MB on disk for 39MB payload) and ~205ms preload time to iterate 70K rows through the SQL engine.

### Alternatives considered

| Backend | Preload | Write | Crash safety | Complexity | On-disk size |
|---------|---------|-------|-------------|------------|-------------|
| **SQLite (current)** | ~205ms | ~30ms | WAL journaling | Low (mature) | 53MB |
| **Flat postcard file** | ~50ms (mmap + deser) | ~50ms (serialize all) | Atomic rename | Low | ~39MB |
| **redb** (pure Rust KV) | ~50ms (mmap, zero-copy values) | ~30ms | ACID, checksummed | Medium | ~42MB |
| **rkyv flat file** (zero-copy) | ~1ms (mmap, no deser) | ~50ms | Atomic rename | High | ~45MB |

### Recommendation: flat postcard file

The simplest alternative that delivers the biggest win.

**Format:**
```
[8 bytes: magic "FSCACHE\0"]
[4 bytes: format version]
[N bytes: postcard-serialized CacheFile]

struct CacheFile {
    schema_version: String,
    head_rev: Option<String>,
    entries: Vec<CacheFileEntry>,  // sorted by path for deterministic output
}
struct CacheFileEntry {
    path: String,
    hash: [u8; 8],
    data: Vec<u8>,  // postcard-serialized CachedFileFact
}
```

**Open**: mmap the file → postcard-deserialize the `CacheFile` header + entries vec → build `HashMap<&str, index>` pointing into the entries vec. The bulk data (postcard blobs in `data` field) stays in the mmap and is deserialized lazily on access, same as today.

**Flush**: serialize the full `CacheFile` to a temp file → `rename()` over the old file. Atomic on all Unix filesystems.

**Expected preload improvement**: ~205ms → ~40-60ms. The savings come from:
- No SQL parsing/planning overhead per row
- No B-tree page traversal
- Sequential I/O (perfect for readahead/mmap)
- No 14MB page overhead
- HashMap built from a contiguous vec, not row-by-row

**Tradeoffs vs SQLite**:
- Pro: 4x faster preload, 25% smaller on disk, no C compilation (drops `rusqlite` dep, saves ~15s build time)
- Pro: simpler code — no connection management, no SQL strings, no Mutex around Connection
- Con: flush rewrites the entire file (~39MB). At current sizes this is ~50ms, acceptable. At 500K files (~300MB) this could become a bottleneck → would need incremental format.
- Con: no `sqlite3` CLI for debugging (mitigated: add a `filescope cache dump` command)
- Con: atomic rename doesn't protect against mid-write power loss leaving a partial temp file (mitigated: fsync before rename)

### When NOT to switch

If the plan is to eventually support partial updates (incremental cache) or if the cache needs to be shared across processes (e.g. editor + CLI), SQLite's ACID and concurrent-reader guarantees become valuable. A flat file would need a locking protocol.

For the current single-process, full-preload pattern, the flat file is strictly better.
