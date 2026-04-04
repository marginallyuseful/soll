# Brief: Specifier Resolution Caching (R6)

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

## Design

### Cache Key

`(specifier, from_dir, context_fingerprint)` — uniquely identifies a resolution because:

- **`specifier`** — the import string being resolved.
- **`from_dir`** — the directory of the importing file. Relative specifiers (`./foo`) resolve differently in different directories. This matches the existing in-run cache key `dir\0specifier`.
- **`context_fingerprint`** — an opaque hash of external state that the resolving reducer depends on (see [Reducer-Declared Cache Dependencies](#reducer-declared-cache-dependencies)). Invalidates entries when topology, config, or filesystem state changes.

Why `from_dir` instead of `from_file_content_hash`? Content hash is computed from file bytes alone (`ContentHash::from_bytes`); it does **not** encode the file's path. Two files with identical content in different directories (e.g. barrel `index.ts` files) produce the same hash, causing cross-contamination: `./utils` would resolve to the wrong target. Using `from_dir` makes the key context-correct and matches the existing in-run cache strategy.

Content hash is still useful for **freshness**: if every file in a directory has changed, cached entries for that directory's specifiers may be stale. But the primary invalidation mechanism is target-side validation (see [Cache Invalidation](#cache-invalidation)), not source-side hash comparison.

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

### Reducer-Declared Cache Dependencies

Specifier resolution depends on more than the importing file. Different reducers depend on different external state:

- **ExtensionProbeReducer** — depends on the set of files that exist on disk. If a file is added or removed, extension probing results may change. Its context fingerprint is derived from the file-set cardinality (a cheap proxy: if files are added/removed, cardinality changes).
- **WorkspaceReducer** — depends on `WorkspaceTopology` (package names, entry points, exports maps). Its context fingerprint is a hash of the serialized topology.
- **Future reducers** (e.g., tsconfig path mapper) — would hash the relevant config file content.

The `SpecifierReducer` trait gains an optional method:

```rust
pub trait SpecifierReducer: std::fmt::Debug {
    fn name(&self) -> &str;

    fn resolve_specifier(
        &self,
        specifier: &str,
        from_file: &Path,
        ctx: &mut ReducerContext<'_>,
    ) -> SpecifierResolution;

    /// Returns a fingerprint of external state this reducer depends on.
    ///
    /// The cache framework includes this fingerprint in the cache key.
    /// When external state changes (topology, config, file set), the
    /// fingerprint changes, causing all entries for this reducer to miss.
    ///
    /// Default: empty (no external dependencies — cache never auto-invalidates
    /// based on context, only via target-side staleness checks).
    fn context_fingerprint(&self, _ctx: &ReducerContext<'_>) -> Option<[u8; 8]> {
        None
    }
}
```

Returning `None` means the reducer opts out of fingerprint-based invalidation (relies solely on target-side staleness checks). Returning `Some(hash)` adds the hash to the cache key.

### Storage

Extend the existing `FactsCache` trait in `crates/store/src/traits.rs` with two new methods:

```rust
fn get_resolution(&self, key: &ResolutionCacheKey) -> Option<CachedResolution>;
fn put_resolution(&self, key: &ResolutionCacheKey, resolution: &CachedResolution);
```

Where `ResolutionCacheKey` is:

```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ResolutionCacheKey {
    pub reducer_name: String,
    pub specifier: String,
    pub from_dir: String,
    pub context_fingerprint: Option<[u8; 8]>,
}
```

Implement in both `MemoryFactsCache` and `SqliteFactsCache`. Resolution entries share the same flush lifecycle as fact entries.

### Integration Point: Pipeline-Level Caching

The cross-run cache is integrated in `Pipeline::execute`, **not** as per-reducer wrappers. This keeps caching centralized alongside the existing in-run cache and avoids wrapper complexity.

The resolution loop in `Pipeline::execute` becomes:

```
for each (from_file, specifier) in facts:
  1. Check in-run resolution_cache(dir\0specifier) → hit: done
  2. On miss, for each reducer:
     a. Build ResolutionCacheKey(reducer.name(), specifier, dir, reducer.context_fingerprint(ctx))
     b. Check cross_run_cache.get_resolution(&key) → hit:
        - If Resolved{path}: validate path exists in file_set/VFS
        - On stale path: treat as miss, continue to (c)
        - On valid hit: convert CachedResolution → SpecifierResolution, done
     c. On miss: call reducer.resolve_specifier(specifier, from_file, ctx)
        - If result != Skip: cache in cross_run_cache, done
  3. Store final result in in-run resolution_cache
```

The `Pipeline` receives an optional `Arc<dyn FactsCache>` for cross-run caching. When `None`, step 2b is skipped entirely (zero overhead).

### Cache Invalidation

Three layers of invalidation:

1. **Context fingerprint** (source-side) — when a reducer's external dependencies change (topology, file set cardinality), the fingerprint changes, causing all entries for that reducer to miss. This is automatic via key inclusion.

2. **Target-side staleness** — on cache hit with `Resolved { path }`, verify the path exists in the current `file_set` (O(1) lookup) or VFS. If missing, treat as cache miss and re-resolve. This catches file deletions and renames.

3. **Orphan cleanup** — entries whose `from_dir` no longer contains any source files become orphaned. They are not actively cleaned; they simply never match and are evicted on the next full cache rebuild. This is acceptable because resolution entries are small (~100 bytes each) and the cache is bounded by the number of unique (specifier, dir) pairs.

### What about source-side invalidation?

When the importing file's content changes, the specifiers it contains may change. But the cache key does not include the file's content hash — it uses `from_dir`. This means:

- **Added specifier**: first resolution for the new specifier misses the cache → correct (resolved fresh).
- **Removed specifier**: the old cache entry persists but is never queried → harmless orphan.
- **Changed specifier**: old entry orphaned, new entry resolved fresh → correct.

The only scenario where source-side content change matters is if the file's directory context affects resolution AND the file hasn't moved. But `from_dir` already captures directory context, so this is covered.

## Expected Impact

~210ms to ~20ms for warm cache. The first run after a change re-resolves only specifiers from directories containing changed files. Unchanged directories (typically 99%+) hit the cache.

## Scope

### In scope

- `CachedResolution` enum in `crates/store/src/types.rs`
- `ResolutionCacheKey` struct in `crates/store/src/types.rs`
- `context_fingerprint` default method on `SpecifierReducer` trait
- `context_fingerprint` implementations on `ExtensionProbeReducer` and `WorkspaceReducer`
- `get_resolution` / `put_resolution` methods on `FactsCache` trait
- Implementations in `MemoryFactsCache` and `SqliteFactsCache`
- Pipeline-level cross-run cache integration in `Pipeline::execute`
- `Pipeline` receives optional `Arc<dyn FactsCache>` via constructor
- `FactsPipelineBuilder` passes its cache to `Pipeline` when present
- Tests: round-trip serialization, cache hit/miss, stale-path validation, fingerprint invalidation

### Out of scope

- Incremental graph update (Phase 4 from the git-aware cache brief)
- Cross-machine cache sharing
- Cache eviction for resolution entries
- TSConfig path mapper reducer (would be a separate brief)
