# 25 — Resolution & Graph Cache

## Problem

With facts fully cached (100% tier-1 hit rate), the resolve loop and graph
construction dominate total build time. On personio-web (70,799 files):

```
factsMs:        202ms  (88ms parallel + 114ms merge)
workBuildMs:     79ms
resolveLoopMs:  729ms  (specifier reducers 433ms + overhead 296ms)
cacheFlushMs:   116ms
────────────────────────
pipeline total: 1,171ms  (of 1,487ms)
```

The resolve loop recomputes the same specifier resolutions and rebuilds the
same graph edges every run — even when no files changed.

## Design

Two new cache layers that sit above the existing facts cache:

### Layer 1: Resolution Cache

Persists the resolve loop's specifier resolution results across runs. On
subsequent runs, pre-populates the in-memory resolution cache so the
reducer chain is skipped for cached specifiers.

**Storage**: `.filescope/cache.resolutions` — postcard-serialized, same
atomic flush pattern as facts cache.

**Key**: `(directory_prefix, specifier)` — both strings, no InternIds
(not stable across runs).

**Value**: `(resolved_path, reducer_name)` — the resolved file's
root-relative path and which reducer produced the result.

**Three cache scopes** determined by each reducer's declared `cache_scope`:

| Scope | Invalidation | Example reducers |
|-------|-------------|-----------------|
| `Core` | Only entries FROM changed files | ExactMatch |
| `FileLocal` | Entries FROM changed files; full discard on file set change | FileRelative, ExtensionProbe |
| `Global` | Full discard on ANY change (content or file set) | Workspace, TsconfigPaths |

**Trait extension** — add to `SpecifierReducer`:

```rust
fn cache_scope(&self) -> CacheScope { CacheScope::Global }
```

`CacheScope` is an enum:

```rust
pub enum CacheScope {
    /// Resolution depends only on (from_file, specifier, file_set).
    /// Safe to reuse when other files change. Invalidated only when the
    /// importing file changes or the file set changes.
    FileLocal,
    /// Resolution may depend on other files' content or out-of-band data.
    /// Must invalidate all cached results when any file changes.
    Global,
}
```

Core scope is a distinct treatment for ExactMatch specifically: it is
always incrementally safe regardless of file set changes because
ExactMatch is pure path identity — it checks whether the specifier
string exactly matches a file in the file set. Adding/removing unrelated
files cannot change an ExactMatch result for a different specifier. The
resolve loop identifies ExactMatch wins by reducer name and stores them
in the Core tier.

**Invalidation key**: `hash(file_set_sorted, active_reducer_names,
config_hash)`. Stored in the cache header. If the key doesn't match on
load, discard the entire resolution cache (all scopes).

**Incremental update logic** (when invalidation key matches):

1. Determine changed files from facts collection (cache misses + tier-2
   hits).
2. If file set changed (files added or removed):
   - Core entries: invalidate only entries FROM changed files.
   - FileLocal entries: discard all.
   - Global entries: discard all.
3. If content-only change (file set unchanged):
   - Core entries: invalidate entries FROM changed files.
   - FileLocal entries: invalidate entries FROM changed files.
   - Global entries: discard all.
4. Pre-populate the resolve loop's `resolution_cache: FxHashMap` from
   surviving entries.
5. Resolve loop runs — cache hits skip reducers, misses run the chain.
6. After the loop, persist all three tiers.

**Expected savings**: For a content-only 1-file change, Core + FileLocal
caches survive. ExactMatch (5ms), FileRelative (90ms), ExtensionProbe
(130ms) are cached. Only Workspace (195ms) re-resolves.
Net: ~225ms saved of 433ms reducer time.

### Layer 2: Graph Cache

Caches the full `ImportGraph` after specifier resolution but before
graph/enrichment reducers. When nothing changed, loads the graph directly
and skips facts + resolution entirely.

**Storage**: `.filescope/cache.graph` — postcard-serialized.

**Contents**:
- Serialized `ImportGraph` (nodes, edge arena, forward/reverse indices,
  external nodes). All `FileId` values converted to root-relative path
  strings for serialization (InternIds not stable across runs).
- The `Interner` string table (all unique strings from the graph).
- Invalidation key.

**Invalidation key**: `hash(facts_cache_revision, file_set_hash,
config_hash, resolution_cache_version)`. If any fact changed, file
added/removed, or config changed — graph cache miss.

**Graph cache hit path** (nothing changed):
```
Load graph + interner from cache.graph     ~50ms
Run graph/enrichment reducers               ~7ms
Compute affected set                        ~0ms
────────────────────────────────────────────
Total:                                     ~60ms
```

**Graph cache miss** (1 file changed, resolution cache helps):
```
Facts collection (1 parse + 70K cache hits)  ~100ms
Base graph + work build                       ~90ms
Resolution (mostly cached)                    ~50ms
Graph/enrichment reducers                      ~7ms
Persist caches                                ~50ms
────────────────────────────────────────────
Total:                                       ~300ms
```

**What's NOT cached**: `parsed_files` and `diagnostics` from
`GraphBuildResult`. These are only needed for `--explain` mode and error
reporting, not for affected-set computation. Reconstructed from the facts
cache on demand if needed.

**Graph/enrichment reducers always run** — even on graph cache hit. The
graph cache stores the pre-reducer graph. Reducers can use out-of-band
data that we don't track, so their output cannot be cached reliably.

### Integration — how the caches interact

**Startup decision tree** (in `graph_builder.rs`):

```
1. Load facts cache (existing)
2. Load resolution cache (new)
3. Load graph cache (new)

4. Check graph cache invalidation key
   |-- HIT: deserialize graph, skip to step 8
   |-- MISS: continue

5. Run facts collection (existing 3-tier cache)
   -> FactsMap + set of changed files

6. Determine resolution cache validity:
   |-- File set changed + Global reducers: discard Global + FileLocal
   |-- Content-only: discard changed files' entries per scope

7. Run resolve loop with pre-populated resolution cache
   -> ImportGraph (pre-reducer)

8. Run graph/enrichment reducers (always)

9. Persist:
   - Facts cache (existing)
   - Resolution cache (Core + FileLocal + Global tiers)
   - Graph cache (pre-reducer ImportGraph + invalidation key)
```

**Cache files**:
- `.filescope/cache.bin` — facts (existing, unchanged)
- `.filescope/cache.bin.oids` — OID snapshot (existing, unchanged)
- `.filescope/cache.resolutions` — resolution cache (new)
- `.filescope/cache.graph` — graph cache (new)

**`--no-cache` flag**: Disables all caches. Existing behavior preserved.

## Dependencies

- `serde` derive on `ImportGraph`, `FileNode`, `FileEdge`, `EdgeKind`,
  `SymbolFlow`, `ExternalNode` (for postcard serialization).
- New `CacheScope` enum in `crates/graph/src/reducer/types.rs`.
- `cache_scope()` method added to `SpecifierReducer` trait with default
  `Global`.

## Scope exclusions

- No incremental graph reducer execution (always re-run from scratch).
- No `--explain` mode support from graph cache (requires `parsed_files`).
- No resolution cache for graph/enrichment reducers (only specifier
  reducers).
