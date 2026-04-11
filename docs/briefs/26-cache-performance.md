# 26 — Cache Performance Optimization

## Problem

With the resolution and graph caches from brief 25 landed, the graph
cache hit path (clean working tree) runs in ~513ms on personio-web
(70,799 files). But the **1-file source change** path — the common
developer case — takes ~1,500ms, which is **slower than the pre-cache
baseline** (~1,100ms). Profiling shows the overhead comes from:

```
1-file change breakdown (personio-web, 70,799 files):

  inv_key:             15ms   sort 70K strings + hash
  changed_file_set:   233ms   stat 70K files via CacheValidator
  ext_index:           59ms   rebuild extension index from file set
  topology:           107ms   package.json discovery + entry-point probing
  facts:              160ms   iterate 70K files, re-intern cached strings
  materialize:        383ms   re-intern 87K resolution cache entries
  Workspace reducer:   72ms   all Global entries discarded, re-resolved
  graph_store:         67ms   serialize 70K-node graph
  res_store:           63ms   serialize resolution entries
  disk_flush:         153ms   write 3 cache files + fsync
  ───────────────────────────
  overhead total:   1,312ms   (of 1,500ms)
  actual work:       ~188ms   (parse 1 file + resolve its imports)
```

The root cause: every run rebuilds the interner from scratch, re-interns
all cached data, recomputes derived structures (extension index,
topology) that haven't changed, and synchronously flushes caches before
returning results.

## Design

### 1. Persisted Interner

Store the interner's string table in the facts cache file. Cached facts
use `InternId` (4-byte u32) instead of `String` fields.

**On-disk layout:**
```
[8B magic][4B version]
[postcard: string_count: u32]
[postcard: strings: Vec<String>]        ← interner string table
[postcard: schema_version: String]
[postcard: head_rev: Option<String>]
[postcard: entry_count: u32]
[per entry: CompactCacheEntry]          ← facts with InternIds, not strings
```

**Load path:** Read string table → build `Interner` via `from_parts`
(one pass over the Vec, rebuild the FxHashMap). All cached fact entries
use IDs that index directly into this table. Tier-1 and tier-2 cache
hits require zero per-string interning.

**New/changed files:** The interner loaded from cache is passed to the
pipeline. Strings discovered during parsing get appended — IDs grow
monotonically from where the cache left off. No existing IDs are
invalidated.

**Flush:** Write the current interner's string table + compact facts.
The string table grows monotonically — removed files leave unreferenced
entries but these are small (a few bytes each) and bounded by the
project's total historical file count. A full compaction only happens
on cache version bumps or corruption recovery, not on every flush.

**`from_cached` / `from_cached_concurrent` eliminated.** Cache hits
return facts with IDs already valid in the loaded interner. The
`ExtractPayload::Cached` → parallel interning path from brief 25's
Task 8 becomes unnecessary.

**`ConcurrentInterner` seeded from cache.** The parallel extraction
phase currently starts with an empty `ConcurrentInterner`. With a
persisted interner, it starts pre-populated. New strings from cache
misses are appended. The `into_interner()` conversion merges new entries
with the cached base.

**Expected savings:** ~520ms (160ms facts interning + 383ms resolution
cache materialization → ~20ms total).

### 2. Cached Extension Index

The `ExtensionIndex` (`FxHashMap<String, String>`, ~350K entries) is a
pure function of the file set. Persist to `.filescope/cache.ext-index`.

**Invalidation key:** `xxh3_64(order_independent_file_set_hash)`. If a
file is added, removed, or renamed, the key changes and the index is
rebuilt. Content changes don't affect it.

**Expected savings:** 59ms → ~1ms on file-set-unchanged runs.

### 3. Cached Topology

`WorkspaceTopology` is persisted to `.filescope/cache.topology`.

**Invalidation key:** `xxh3_64(file_set_hash + sorted_package_json_content_hashes)`.
The topology depends on which files exist (to discover package.json
locations and probe entry points) and the contents of all package.json
files (workspace declarations, exports maps, main fields). Content
hashes are the xxh3 hashes from the facts cache for package.json files.

**Serde requirement:** `WorkspaceTopology` and its contained types
(`WorkspacePackage`, etc.) need `Serialize`/`Deserialize` derives.

**Expected savings:** 107ms → ~1ms on topology-unchanged runs.

### 4. Topology-Aware Resolution Cache Scope

Add `CacheScope::TopologyDependent` to express reducers whose results
depend on topology/config but not on source file contents.

```rust
pub enum CacheScope {
    FileLocal,
    TopologyDependent,
    Global,
}
```

**Updated reducer assignments:**

| Reducer | Current | New |
|---|---|---|
| ExactMatch | FileLocal | FileLocal |
| FileRelative | FileLocal | FileLocal |
| ExtensionProbe | FileLocal | FileLocal |
| Workspace | Global | TopologyDependent |
| TsconfigPaths | Global | TopologyDependent |
| PackageManager | Global | TopologyDependent |
| Kotlin | Global | Global |
| Php | Global | Global |

**Invalidation logic:** When the resolution cache invalidation key
matches and the topology invalidation key also matches:

- **FileLocal:** discard entries FROM changed files' directories.
- **TopologyDependent:** keep all entries (topology unchanged, source
  changes don't affect them).
- **Global:** discard all if any file changed.

When topology HAS changed, TopologyDependent entries are discarded
along with Global.

**Expected savings:** 72ms (Workspace) → ~0ms on source-only changes.

### 5. Skip Unnecessary Work

**5a. O(1) graph cache gating.** Add
`CacheValidator::has_oid_changes() -> bool` (returns
`!self.changed_oids.is_empty()`). Use this to gate the graph cache
check instead of computing the full `changed_file_set` (which stats
70K files). The full changed set is computed lazily only when the
resolution cache invalidation needs it.

**Expected savings:** 233ms → 0ms on the graph cache miss path.

**5b. Skip graph cache write on dirty trees.** If
`has_oid_changes()`, skip `graph_to_cached` and `store_graph_cache`.
The graph cache is all-or-nothing — any working-tree change
invalidates it. Persisting a stale graph is wasted work. Resolution
cache is always persisted (incrementally valid).

**Expected savings:** 135ms (graph_store + portion of disk_flush).

**5c. Incremental file set hash.** Replace the sorted-then-hashed
approach (15ms) with an order-independent hash: xor or sum of
per-file xxh3 hashes. Detects add/remove/rename without sorting.

**Expected savings:** 15ms → <1ms.

### 6. Background Cache Flush

After building `GraphInput`, spawn the cache flush onto a background
`std::thread::spawn`. The thread takes ownership of:

- `Arc<dyn FactsCache>` (already Arc'd)
- Serialized resolution cache entries
- Serialized graph cache (if applicable per 5b)
- OID snapshot pairs
- head_rev string

Return `GraphInput` to the consumer immediately. If the process exits
before flush completes, next run starts cold — acceptable since caching
is best-effort.

**Expected savings:** 153ms removed from the critical path on every
run (not just dirty trees).

## Projected Impact

**1-file source change (common developer case):**

| Phase | Before | After | Savings |
|---|---|---|---|
| inv_key | 15ms | ~1ms | incremental hash |
| changed_file_set | 233ms | 0ms | deferred |
| facts (70K cached) | 160ms | ~15ms | persisted interner |
| materialize pre_resolved | 383ms | ~5ms | IDs already valid |
| ext_index | 59ms | ~1ms | cached |
| topology | 107ms | ~1ms | cached |
| Workspace reducer | 72ms | ~0ms | TopologyDependent |
| graph_store + disk_flush | 287ms | 0ms | background + skip |
| **Total** | **~1,500ms** | **~250ms** | **6x faster** |

**Clean tree (graph cache hit):** ~513ms → ~250ms.

## Dependencies

- `serde` derives on `WorkspaceTopology` and contained types (crates/core).
- `Interner::from_parts` made `pub` (currently `pub(crate)`).
- `CacheValidator::has_oid_changes()` method (crates/git-index).
- Cache version bump (breaking format change triggers cold start on
  upgrade).

## Scope Exclusions

- No incremental graph update (1-file change still runs full pipeline,
  just faster).
- No `--explain` mode from graph cache (requires parsed_files).
- No resolution cache for graph/enrichment reducers (only specifier
  reducers).
