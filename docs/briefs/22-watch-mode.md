# Brief: Watch Mode

## Problem

Every time a file changes during `jest --watch`, the watch plugin pays the full graph-build cost again: git discovery, topology scan, tree-sitter parsing of every file, specifier resolution, and DAG construction. On a 70k-file repo the cold pipeline takes ~3.6s.

The NAPI layer currently does not use the facts cache, git-unchanged set, or extension index — optimizations the CLI already has. A warm-cache CLI run on the same repo takes ~1.4s, with facts dropping from 2.4s to 200ms.

Most of that remaining 1.4s is one-time setup (topology discovery, git listing, cache preload, git-unchanged computation) that doesn't need to repeat on every file change.

## Goal

Add a `rebuild` method to `FileScope` that re-runs the pipeline without repeating one-time setup. Two trigger modes:

- **Manual**: caller tells us which files changed, we rebuild. This is the priority — Jest already has its own watcher.
- **Automatic** (stretch): we watch the filesystem ourselves and rebuild on change.

## Approach

Keep the architecture simple: **no incremental graph mutation**. Instead:

1. **First build** (`constructor`): full pipeline as today, but now wire up the facts cache, extension index, and git-unchanged set (matching what the CLI already does). Cache the discovery result, topology, config, file_set, and extension_index on the instance.
2. **Rebuild** (`rebuild(changedFiles)`): update file_set/extension_index for added/removed files, invalidate facts cache for changed files, then re-run the full pipeline. The facts cache ensures only changed files get re-parsed. Reducers can cache their own expensive intermediate work (e.g. parsed config files) across rebuilds via an imperative cache API on the context.

### Why not incremental graph updates?

- The facts cache already gives us 12x on the parsing phase — the dominant cost.
- Reducer + base graph time (~240ms on 70k files) is acceptable for a watch rebuild.
- No new mutable-graph machinery needed. The pipeline stays pure: input → output.
- Correctness is trivial — each rebuild produces a fresh, complete graph. No stale-edge bugs.

### NAPI API surface

```ts
class FileScope {
  // Existing — unchanged
  constructor(options: GraphOptions);
  get graph(): GraphResult;
  getAffectedFiles(changedFiles: string[]): AffectedResult;
  getFiles(): string[];

  // New
  /**
   * Invalidates the given files in the facts cache and rebuilds the graph.
   * Updates file_set and extension_index for added/removed files.
   * Reuses cached discovery, topology, and config.
   * Returns updated graph stats.
   */
  rebuild(changedFiles: string[]): GraphResult;
}
```

### What `rebuild(changedFiles)` does

1. Update `file_set` and `extension_index`:
   - For each file in `changedFiles`: if it doesn't exist on disk, remove from `file_set`.
   - Check for new files (exist on disk but not in `file_set`) and add them.
   - Rebuild `extension_index` from the updated `file_set`.
2. Invalidate facts cache entries for `changedFiles` (forces re-parse).
3. Re-run `FactsPipelineBuilder::build()` with:
   - Same `root`, `config` from the first build.
   - Updated `file_set` and `extension_index`.
   - Updated `files` list (reflecting adds/removes).
   - The facts cache — unchanged files are tier-1/tier-2 hits.
   - `git_unchanged = None` — not needed since cache entries for changed files are already invalidated.
4. Replace `self.result` with the new `GraphBuildResult`.
5. Return updated graph stats.

### Reducer caching

#### Remove `context_fingerprint`

The existing `context_fingerprint()` method on `SpecifierReducer` is unused by the pipeline and follows a wrong model (upfront declaration when reducers discover dependencies at runtime). Remove it.

#### Remove the pipeline's in-run resolution cache

The pipeline currently deduplicates specifier resolutions within a single run via `FxHashMap<String, SpecifierResolution>` keyed by `(dir\0specifier)`. This is an internal optimization of the pipeline, not a reducer concern. For watch mode it adds complexity (tagging entries by reducer, cross-run promotion) without clear benefit — the reducers themselves are fast; it's their I/O (parsing config files) that's expensive.

Remove the resolution cache from the pipeline. Resolution deduplication within a run is a nice-to-have that can be re-added later if profiling shows it matters.

#### Imperative reducer cache API

Give reducers an opaque, typed cache on the context they can use to store and retrieve their own intermediate results across rebuilds. The reducer owns the cache key design and invalidation logic — the core system just provides storage.

```rust
/// Type-erased cache bucket that reducers use to persist data across rebuilds.
///
/// Each reducer gets its own isolated namespace (keyed by reducer name).
/// The cache lives on the `FileScope` instance and survives across `rebuild()` calls.
/// Reducers are responsible for their own invalidation — the core system
/// just stores and retrieves `Any` values.
pub struct ReducerCache { /* TypeMap or HashMap<TypeId, Box<dyn Any>> */ }

impl ReducerContext<'_> {
    /// Returns a mutable reference to this reducer's persistent cache.
    ///
    /// The cache survives across pipeline runs (rebuild calls).
    /// Each reducer gets an isolated namespace — no cross-reducer access.
    /// Reducers use this to cache expensive intermediate work like parsed
    /// config files, and are responsible for invalidating stale entries
    /// (e.g. by checking file content hashes before using cached parse results).
    fn cache(&mut self) -> &mut ReducerCache;
}

impl ReducerCache {
    /// Retrieves a cached value by type, or None if not present.
    fn get<T: 'static>(&self) -> Option<&T>;

    /// Stores a value, replacing any previous value of the same type.
    fn insert<T: 'static>(&mut self, value: T);
}
```

**How reducers use it:**

```rust
// TsconfigPathsReducer — caches parsed tsconfig.json files
impl SpecifierReducer for TsconfigPathsReducer {
    fn resolve_specifier(&self, specifier: &str, from_file: &Path, ctx: &mut ReducerContext<'_>) -> SpecifierResolution {
        // Get or create the tsconfig store from the cross-rebuild cache
        let store = ctx.cache()
            .get::<TsconfigStore>()
            .cloned()
            .unwrap_or_else(TsconfigStore::new);

        // TsconfigStore already caches by directory internally.
        // On rebuild, cached entries for unchanged tsconfig.json files
        // are still valid. The store can check content hashes before
        // returning cached parse results.
        let result = store.resolve(specifier, from_file, ctx.vfs, ctx.root, ctx.interner);

        ctx.cache().insert(store);
        result
    }
}
```

```rust
// PackageManagerReducer — caches parsed lockfile index
impl SpecifierReducer for PackageManagerReducer {
    fn resolve_specifier(&self, specifier: &str, from_file: &Path, ctx: &mut ReducerContext<'_>) -> SpecifierResolution {
        // Reuse cached lockfile index if available
        let index = ctx.cache()
            .get::<LockfileDependencyIndex>()
            .cloned()
            .unwrap_or_else(|| parse_lockfile(ctx.root, ctx.vfs));

        let result = index.lookup(specifier);
        ctx.cache().insert(index);
        result
    }
}
```

**Per-reducer cache usage:**

| Reducer | What it caches | Invalidation strategy |
|---------|---------------|----------------------|
| ExactMatch | Nothing | N/A — stateless, fast |
| FileRelative | Nothing | N/A — stateless, fast |
| ExtensionProbe | Nothing | N/A — uses file_set/extension_index directly |
| PackageManager | `LockfileDependencyIndex` (parsed lockfile) | Check lockfile content hash before reuse; re-parse if changed |
| Workspace | Topology-derived resolution data | Check relevant package.json hashes; re-derive if changed |
| TsconfigPaths | `TsconfigStore` (parsed tsconfig.json files) | Store already caches by directory; add content hash check before returning cached parse |

**Key properties:**

- **Reducers own invalidation.** The core system doesn't need to understand what reducers cache or when it's stale. Each reducer checks freshness before using cached data (e.g. hash the file, compare to stored hash).
- **Cache is typed.** Reducers store concrete types (`TsconfigStore`, `LockfileDependencyIndex`), not serialized blobs. No serde overhead.
- **Cache is optional.** Reducers that don't benefit (ExactMatch, FileRelative, ExtensionProbe) simply don't use it. Zero cost for non-participants.
- **Existing internal caches migrate naturally.** `TsconfigPathsReducer` already has a `TsconfigStore` field with a `RefCell<HashMap>` cache. It moves from a per-pipeline-instance field to the cross-rebuild `ReducerCache`. `PackageManagerReducer` already receives a pre-parsed `LockfileDependencyIndex` at construction — it moves to the cache.

### What the jest watch plugin changes to

```ts
class FileScoprWatchPlugin {
  private scope: FileScope;
  private testsToRun: Set<string> | null = null;

  constructor(options) {
    this.scope = new FileScope({ root: gitRoot, include: [] });
  }

  apply(hooks) {
    hooks.onFileChange(() => {
      const changedFiles = getChangedFiles(this.gitRoot);
      // Rebuild graph — only changed files re-parsed, rest from cache
      this.scope.rebuild(changedFiles);
      // Compute affected set against the fresh graph
      const result = this.scope.getAffectedFiles(changedFiles);
      this.testsToRun = new Set(
        result.affectedFiles.map(f => path.resolve(this.gitRoot, f.path))
      );
    });
  }
}
```

### Expected cost per rebuild (70k-file repo, warm cache)

| Phase | Cost | Notes |
|-------|------|-------|
| Facts (cached) | ~200ms | Only changed files re-parsed; rest tier-1 hits |
| Base graph | ~10ms | |
| Specifier reducers | ~211ms | Reducers always run, but config parsing is cached |
| Enrichment | ~18ms | |
| **Total** | **~440ms** | vs. ~3,600ms cold, ~1,400ms current warm CLI |

The ~960ms saved vs. current warm CLI comes from skipping: topology discovery (100ms), git listing (44ms), git-unchanged computation (200ms), cache preload (part of 586ms overhead).

The reducer cache saves the per-reducer config parsing cost (lockfile, package.json, tsconfig.json) but not the per-specifier resolution cost. The 211ms specifier time is mostly iteration + hash lookups, not I/O — already fast.

### Automatic mode (stretch goal)

```ts
class FileScope {
  // Starts a filesystem watcher. On each change, calls rebuild() internally
  // and fires the callback with the updated graph result.
  watch(cb: (result: GraphResult) => void): void;
  // Stops the watcher.
  unwatch(): void;
}
```

Uses the `notify` crate on the Rust side. Debounces FS events, then calls `rebuild` internally.

## Prerequisites

The NAPI layer currently passes `None` for facts cache, extension index, and git-unchanged. Before watch mode, we need to:

1. Wire up `FlatFileCache` in the NAPI `FileScope` constructor (same as CLI does today).
2. Build and cache `ExtensionIndex` and `file_set` on the instance.
3. Compute `git_unchanged` on first build.

This is useful independent of watch mode — it makes the first `getAffectedFiles` call faster too.

## Out of scope

- Incremental graph mutation (surgically updating edges). The full-rebuild-with-cache approach is simpler and fast enough.
- Persisting the graph across jest restarts.

## Success criteria

- `rebuild()` on a 70k-file repo completes in <500ms (vs. ~3,600ms cold baseline).
- Graph correctness: `rebuild` produces the same graph as a fresh `new FileScope()`.
- No API breakage: existing constructor and query methods unchanged.
