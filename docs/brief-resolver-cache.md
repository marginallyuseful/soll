# Brief: Specifier Resolver Caching (R6)

## Problem Statement

The specifier resolution phase re-resolves every import specifier on every run. `ExtensionProbeReducer` takes ~142ms and `WorkspaceReducer` takes ~65ms on personio-web (70K files), totalling ~210ms. For unchanged files whose dependencies also have not changed, resolution results are stable. Caching resolution results would skip ~95% of filesystem probing.

The pipeline already has a per-run in-memory `(dir, specifier)` cache in `Pipeline::execute` (see `resolution_cache` in `pipeline.rs`). This eliminates duplicate lookups within a single run but provides no benefit across runs. This brief covers **cross-run** caching of specifier resolution results.

## Current Data Flow

```
Pipeline::execute
  for each (from_file, specifier) in facts:
    check in-run resolution_cache(dir\0specifier) → hit or miss
    on miss:
      ExtensionProbeReducer::resolve_specifier(specifier, from_file, ctx)
        → probes file_set or VFS for extensions (.ts, .tsx, .js, etc.)
      WorkspaceReducer::resolve_specifier(specifier, from_file, ctx)
        → looks up workspace topology, resolves entry point
    store result in resolution_cache
    add edge to graph
```

The extension probe and workspace reducers perform filesystem I/O or set lookups for every cache miss. With 70K files averaging 5-10 imports each, that is 350K-700K resolution attempts per run (though the in-run cache reduces actual reducer calls).

## Design

### Cache Key

`(specifier_string, from_file_content_hash)` — uniquely identifies a resolution because:
- The specifier string determines what is being imported.
- The `from_file_content_hash` captures the importing file's identity. If the file moves or its directory changes, its content hash changes (different path context). The content hash also invalidates when the file is edited, which is correct because edits might change which specifiers appear.

Why content hash instead of path? A content-addressed key is automatically invalidated when the importing file changes, without needing to track which files moved or were renamed. It also means the cache entry is valid regardless of the file's current path.

### Cache Value

`SpecifierResolution` contains `FileId` which is a run-local `InternId`. The cached form must use path strings instead:

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedResolution {
    Resolved { path: String },
    External { package_name: String },
    Unresolved,
    Skip,
}
```

On cache hit, the path string is re-interned into the current run's interner to produce a `FileId`.

### Storage

Extend the existing `FactsCache` trait in `crates/store/src/traits.rs` with two new methods:

```rust
fn get_resolution(&self, specifier: &str, from_hash: &[u8; 8]) -> Option<CachedResolution>;
fn put_resolution(&self, specifier: &str, from_hash: &[u8; 8], resolution: &CachedResolution);
```

Implement in both `MemoryFactsCache` and `SqliteFactsCache`. Resolution entries share the same flush lifecycle as fact entries.

### Integration Point

Add a `CachingReducerWrapper` struct in `crates/graph/src/reducer/builtins/caching.rs` that wraps any `SpecifierReducer` and a cache reference. The wrapper:

1. Looks up `from_file`'s `ContentHash` from the `FactsMap` in `ReducerContext`.
2. Checks the cache with `(specifier, content_hash)`.
3. On hit: converts `CachedResolution` back to `SpecifierResolution` (re-interning paths).
4. On miss: delegates to the inner reducer, then caches the result.

In `FactsPipelineBuilder::build`, wrap `ExtensionProbeReducer` and `WorkspaceReducer` with `CachingReducerWrapper` when a cache is available.

### Cache Invalidation

The cache is content-addressed: when a file changes, its content hash changes, so all resolution entries keyed by the old hash become orphaned. No explicit invalidation is needed. Orphaned entries are cleaned up on the next full cache flush (they simply are not re-inserted).

For target-side invalidation (the resolved file is deleted or moved): the resolution cache returns a stale path. However, this is harmless because:
- The stale path will not appear in the current run's file set, so the graph builder will not find a node for it.
- The next run after the change will re-extract the importing file (content unchanged, but target gone), producing a cache miss for the resolution (the inner reducer returns Unresolved), which overwrites the stale entry.

Actually, this is a subtlety: if the importing file's content has NOT changed but the target file was deleted, the cache key `(specifier, from_hash)` still matches and returns the old resolved path. This would produce a stale edge. To handle this, the cache wrapper should verify that a `Resolved { path }` result still refers to a file in the current file set before accepting it. If the path is missing, treat it as a cache miss and re-resolve.

## Expected Impact

~210ms to ~20ms for warm cache. The first run after a change re-resolves only specifiers from changed files. Unchanged files (typically 99%+) hit the cache.

## Scope

### In scope

- `CachedResolution` enum in `crates/store/src/types.rs`
- `get_resolution` / `put_resolution` methods on `FactsCache` trait
- Implementations in `MemoryFactsCache` and `SqliteFactsCache`
- `CachingReducerWrapper` in `crates/graph/src/reducer/builtins/caching.rs`
- Integration in `FactsPipelineBuilder::build` (wrap reducers when cache is present)
- Tests: round-trip serialization, cache hit/miss, stale-path validation

### Out of scope

- Incremental graph update (Phase 4 from the git-aware cache brief)
- Cross-machine cache sharing
- Cache eviction for resolution entries
