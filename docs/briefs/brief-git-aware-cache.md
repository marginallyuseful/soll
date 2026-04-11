# Brief: Git-Aware Per-File Computation Cache

## Problem Statement

Every invocation of `filescope affected` or `filescope inspect` re-parses and re-extracts facts for *every* file in the workspace, even when the vast majority have not changed since the last run. In a ~926-file monorepo the facts phase takes ~30-50ms (post-oxc migration), which is acceptable — but as workspaces grow to 5k-20k files, this linear cost will dominate the pipeline and break the "millisecond-level feedback" promise.

The key observation: **parsing is a pure function of file contents**. Given the same bytes, `extract_file_fact` always produces the same `FileFact`. Since git already tracks content identity via object hashes, we can use the git object hash (or our own `ContentHash`) as a cache key to skip re-parsing unchanged files entirely.

## Current Data Flow

```
discovery (git ls-files)
  → all_files: Vec<PathBuf>
    → collect_facts(all_files)          ← re-parses everything
      → par_iter: extract_file_fact(path) → FileFact
      → sequential merge: remap InternIds
    → FactsMap
      → BaseGraphBuilder → ImportGraph
        → Reducer Pipeline → enriched graph
          → AffectedSet BFS
```

The cache intercepts at `collect_facts`: for each file, check whether a cached `FileFact` exists for the current content hash. If yes, load from cache instead of parsing. If no, parse and store.

## Design

### Cache Identity

Each cached entry is keyed by:

- **Root-relative path** (forward-slash normalized `RootRelativePath`)
- **Content hash** (`ContentHash`, xxHash3-64 of file bytes)

The content hash makes the cache *content-addressed*: if a file is reverted to a previous version, the old cache entry is still valid. Path is needed because `FileId` and interner state are run-local — the cache stores the *portable* form.

### Granularity: One File Per Entry

Each cache entry stores the fact extraction result for a single file. This means:

- Cache hits and misses are independent per file
- A single changed file invalidates only its own entry
- Storage overhead scales linearly with file count, not combinatorially

### What Gets Cached

A `CachedFileFact` stores the portable (string-based) representation of a `FileFact`:

```rust
/// Serialisable per-file fact entry, free of InternId references.
struct CachedFileFact {
    /// Root-relative path (cache key component).
    path: String,
    /// xxHash3-64 of file bytes (cache key component).
    content_hash: [u8; 8],
    /// File category.
    category: FileCategory,
    /// Portable parse result with string specifiers/symbols.
    imports: Vec<CachedImportRecord>,
    exports: Vec<CachedExportRecord>,
    dynamic_imports: Vec<CachedDynamicImportRecord>,
    test_cases: Vec<CachedTestCaseRecord>,
}
```

Import/export records use raw strings instead of `InternId`/`ModuleSpecifier`/`SymbolId`. On cache load, strings are re-interned into the current run's interner. This avoids coupling the cache to interner state.

### Storage Backend

A single-file SQLite database at `<root>/.filescope/cache.db` (gitignored). SQLite because:

- Single-file, zero-config, no daemon
- Concurrent reads from parallel rayon workers (WAL mode)
- Atomic writes — no corruption on crash
- Built-in LRU eviction via `PRAGMA max_page_count` or manual GC
- Well-supported in Rust via `rusqlite`

Schema:

```sql
CREATE TABLE facts_cache (
    path        TEXT    NOT NULL,
    hash        BLOB    NOT NULL,  -- 8 bytes, xxHash3-64
    data        BLOB    NOT NULL,  -- postcard-serialised CachedFileFact
    PRIMARY KEY (path)
);

CREATE TABLE cache_meta (
    key         TEXT    NOT NULL,
    value       TEXT    NOT NULL,
    PRIMARY KEY (key)
);
-- Stores: schema_version (composite fingerprint), head_rev (git commit hash)
```

One row per file. `data` is `postcard`-serialised (compact binary, no-std compatible, ~10x smaller than JSON). The primary key is `path` alone — on write, we overwrite the previous entry. `hash` is stored separately for cheap "is this entry still valid?" checks without deserialising `data`.

### Git Revision Tracking

The cache stores the HEAD commit hash at flush time. On the next run, `gix` in-process tree diff computes `cached_rev..HEAD` to identify files changed in git. Combined with dirty working-tree files, this produces a "needs-validation" set. Files NOT in this set skip file I/O entirely — loaded from cache by path alone.

### Three-Tier Cache Protocol in `collect_facts`

```
For each file (in parallel via rayon):

Tier 1 — Git-unchanged (no I/O):
  File NOT in git diff set AND NOT dirty in working tree
  → cache.get_by_path(path) → CachedFileFact → intern → done
  → Skips: file read, content hash, cache hash comparison

Tier 2 — Git-changed, content-addressed (read + hash):
  File IS in git diff set OR dirty
  → Read file bytes, compute ContentHash
  → cache.get_by_content(path, hash) → hit if content matches
  → Skips: parsing on hash match

Tier 3 — Cache miss (full parse):
  → No cache entry, or hash mismatch
  → Full extract_file_fact → store result in cache
```

When the git revision is unavailable (first run, branch switch where `cached_rev` is unreachable): all files go through Tier 2.

### Concurrency

The cache preloads all entries into an in-memory `HashMap` at open time (single `SELECT *`). During the parallel phase, rayon workers read from this HashMap with zero lock contention. Cache writes go to a pending buffer and are flushed in one SQLite transaction after the pipeline completes.

### CLI Cache Statistics

The timing envelope includes per-tier hit counters and cache I/O time:

```json
{
  "timing": {
    "factsMs": 4,
    "factsCache": {
      "tier1Hits": 900,
      "tier2Hits": 23,
      "misses": 3,
      "hitRate": 0.997,
      "readUs": 200,
      "writeUs": 100
    }
  }
}
```

- `tier1Hits` — files served from cache by path alone (git-unchanged, no file I/O)
- `tier2Hits` — files served from cache by content hash match (read + hash, no parse)
- `misses` — files fully parsed (cache miss or hash mismatch)
- `hitRate` — `(tier1Hits + tier2Hits) / total`
- `readUs` / `writeUs` — wall-clock microseconds for cache I/O

## Phases That Benefit

### Phase 1: Facts Collection (primary target)

**Impact: skip parsing for unchanged files — O(changed) instead of O(all).**

This is where 80%+ of the pipeline time is spent. In a typical development loop, a developer changes 1-5 files between runs. With caching, only those files are parsed; the remaining 920+ are loaded from cache.

Expected speedup for a warm cache on 926 files with 3 changed:
- Current: ~30-50ms (parse all 926)
- Cached: ~1-3ms (parse 3, deserialise 923)

### Phase 2: Specifier Resolution (future)

The extension probe reducer (`ExtensionProbeReducer`) probes the filesystem for each import specifier, testing multiple extensions. For unchanged files whose *dependencies* also haven't changed, resolution results are stable.

A second cache layer could store `(specifier, from_path, content_hash_of_target) → ResolvedModule`. This is more complex because it depends on *two* files (source and target), but the payoff is eliminating thousands of `is_file` syscalls.

**Not in initial scope** — facts caching delivers the biggest win first.

### Phase 3: Enrichment Reducers (future)

`BarrelClassifierReducer` and `TestClassifierReducer` are cheap (glob matching, re-export counting) and unlikely to benefit from caching. `ContentHashReducer` already uses `ContentHash` from facts, so it's essentially free when facts are cached.

No action needed here.

### Phase 4: Graph Structure (future)

The full `ImportGraph` could be cached and incrementally updated: load the previous graph, invalidate nodes for changed files, re-resolve only their edges. This is a substantially larger design (incremental graph update) and depends on facts caching being in place first.

**Not in initial scope.**

## Scope

### In scope

- New `crates/store/` crate with:
  - `FactsCache` trait (`get_by_path`, `get_by_content`, `put`, `flush`, `stored_revision`)
  - `SqliteFactsCache` backend using `rusqlite` with WAL mode + in-memory preload
  - `CachedFileFact` type with `postcard` serialisation
  - String-based ↔ interned conversion functions (in `crates/facts/`)
- Modify `crates/facts/src/collection.rs`:
  - Accept optional `&Arc<dyn FactsCache>` in `collect_facts`
  - Cache-probe before parse, cache-write after parse
  - Batch writes after parallel phase
- `.filescope/` directory creation and `.gitignore` entry
- Cache statistics in `CollectFactsTiming` (tier1Hits, tier2Hits, misses, hitRate, readUs, writeUs) surfaced in the CLI timing envelope
- `--no-cache` CLI flag to bypass cache (for benchmarking / debugging)

### Out of scope

- Specifier resolution caching (Phase 2 above)
- Incremental graph update (Phase 4 above)
- Cross-machine cache sharing (CI cache upload/download)
- Cache size management / eviction (defer until real-world sizes are measured)
- Caching for Rust files (only TypeScript/TSX initially)
