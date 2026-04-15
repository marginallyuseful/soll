# Unified Cached Graph Builder + JestConfig Optimization

## Summary

Extract a shared `CachedGraphBuilder` in `soll-graph` that both CLI and NAPI call for graph construction with full cache support. Eliminate the NAPI/CLI divergence that causes NAPI to pay 15x more than CLI on warm builds (5.3s vs 354ms). Additionally, optimize `find_closest_config` in JestConfig and VitestConfig reducers from O(files x depth x configs) to O(files x depth), fixing a 2.3s bottleneck at personio-web scale (93K files, 1,700 jest configs).

## Motivation

Performance measurements on personio-web (93K files, 167K edges, 1,700 jest configs):

| Scenario | Time |
|---|---|
| CLI warm (graph cache hit) | 354ms |
| CLI cold (no cache) | 6,672ms |
| NAPI build (every time) | 5,284ms |
| NAPI rebuild (every time) | 5,066ms |
| JestConfig reducer alone | 2,309ms |

NAPI is missing: graph cache, facts blob cache, resolution cache, topology cache, extension index cache, interner seeding. These are implemented in `crates/cli/src/graph_builder.rs` but not in `crates/napi/src/graph_api.rs`.

The `find_closest_config` function does a linear scan of all configs per directory level per file. At 1,700 jest configs, this dominates the pipeline.

## Part 1: `CachedGraphBuilder`

### Location

New module: `crates/graph/src/cached_builder.rs`, exported from `crates/graph/src/lib.rs`.

### API

```rust
/// High-level graph builder with multi-tier caching.
///
/// Wraps `FactsPipelineBuilder` with manifest resolution, blob cache,
/// cache validator, topology/extension-index caching, and manifest
/// writing. Both CLI and NAPI go through this builder to ensure
/// caching behavior never diverges.
pub struct CachedGraphBuilder {
    root: PathBuf,
    config: SollConfig,
    git_cache: Option<Arc<GitCache>>,
    registry: Option<FactCollectorRegistry>,
    files_override: Option<Vec<PathBuf>>,
    base_ref: Option<String>,
    discovery_mode: DiscoveryMode,
    write_manifest: bool,
    store_oid_snapshot: bool,
    source_versioned: bool,
}

impl CachedGraphBuilder {
    pub fn new(root: &Path, config: SollConfig) -> Self;
    pub fn with_git_cache(self, cache: Option<Arc<GitCache>>) -> Self;
    pub fn with_registry(self, registry: FactCollectorRegistry) -> Self;
    pub fn with_files(self, files: Vec<PathBuf>) -> Self;
    pub fn with_base_ref(self, base_ref: &str) -> Self;
    pub fn with_discovery_mode(self, mode: DiscoveryMode) -> Self;
    pub fn with_manifest_write(self, write: bool) -> Self;
    pub fn with_oid_snapshot(self, store: bool) -> Self;

    pub fn build(
        self,
        vfs: &dyn Vfs,
        reducer_cache: &mut ReducerCache,
    ) -> Result<CachedBuildResult, String>;
}
```

### `CachedBuildResult`

```rust
pub struct CachedBuildResult {
    /// The fully constructed import graph.
    pub result: GraphBuildResult,
    /// Absolute workspace root.
    pub root: PathBuf,
    /// Discovery snapshot (all files, changed files, git index).
    pub snapshot: SourceSnapshot,
    /// Workspace topology used during this build.
    pub topology: WorkspaceTopology,
    /// Root-relative file set for extension probing and rebuild.
    pub file_set: FxHashSet<String>,
    /// Extension index for single-lookup resolution.
    pub extension_index: FxHashMap<String, String>,
    /// Per-phase timing breakdown.
    pub timing: CachedBuildTiming,
    /// Background cache flush handle. Caller must join before exit.
    pub flush_handle: Option<JoinHandle<()>>,
}
```

### Internal phases

The `build()` method runs these phases in order:

1. **Discovery** — `GitSourceDiscovery` or `ExplicitSources`
2. **File set** — `FxHashSet<String>` from snapshot
3. **Manifest resolution** — `GitCache::resolve_manifest()` with ancestor walking (up to 100 commits), matching config hash and collector fingerprint
4. **Topology** — from manifest (exact or ancestor hit with no package.json changes) or full `discover_topology_with_files`
5. **Cache validator** — from git index + stored OID snapshot
6. **Extension index** — from manifest (exact hit) or `build_extension_index`
7. **Graph cache check** — on exact manifest hit with no OID changes, deserialize graph and return early
8. **Index sizes** — from git index entries for oversized-file skipping
9. **Resolution cache** — from manifest with per-scope invalidation
10. **Interner seeding** — from manifest string table
11. **Pipeline execution** — `FactsPipelineBuilder::build()` with all cache inputs populated
12. **Manifest write** — when `write_manifest` is true and tree is clean: content hashes, resolution entries, graph bytes, extension index, topology bytes, interner strings
13. **OID snapshot** — when `store_oid_snapshot` is true and git index is available

### What moves from CLI

The following functions move from `crates/cli/src/graph_builder.rs` to `crates/graph/src/cached_builder.rs`:

- `build_graph_with_mode` — becomes `CachedGraphBuilder::build`
- `discover_sources` — moves as-is (internal helper)
- `build_cache_validator` — moves as-is
- `resolve_topology` — moves as-is
- `resolve_extension_index` — moves as-is
- `resolve_resolution_cache` — moves as-is
- `run_pipeline` — moves as-is
- `graph_invalidation_key` — moves as-is
- `resolve_head_rev` — moves as-is
- `build_resolution_cache_entries` — moves as-is

`GraphTiming` merges with a new `CachedBuildTiming` in the graph crate. CLI's `Timing` (output envelope) wraps `CachedBuildTiming` with CLI-only fields (affected_ms, parse_profile presentation).

### What stays in CLI

- `graph_builder.rs` becomes a thin adapter:
  - Constructs `CachedGraphBuilder` from CLI args
  - Converts `CachedBuildResult` + `CachedBuildTiming` to `GraphInput` + `GraphTiming` (CLI's output types)
  - `build_graph_for_diagnose` stays (uses `build_with_attribution`, a pipeline-level feature not needed by the cached builder)
- `file_set_hash.rs` — `order_independent_hash` used by graph invalidation key, moves to graph crate alongside
- `output.rs` — CLI-only JSON envelope types
- `main.rs` — CLI-only arg parsing, lockfile handling, output formatting

### `soll-graph` new dependencies

The cached builder requires these crate dependencies that `soll-graph` may not already have:

- `soll-store` — already a dependency (used by `graph_cache.rs`)
- `soll-discovery` — already a dependency
- `soll-resolver` — already a dependency
- `soll-git-index` — already a dependency
- `xxhash-rust` — needed for `graph_invalidation_key` and `order_independent_hash`
- `postcard` — needed for manifest deserialization (graph cache, topology)

## Part 2: NAPI integration

### Initial build

`SollInner::build` calls `CachedGraphBuilder`:

```rust
pub fn build(input: BuildGraphInput, vfs: &dyn Vfs) -> (Self, JsGraphResult) {
    let root = PathBuf::from(&input.root);
    let config = input.config
        .unwrap_or_else(|| SollConfig::load_or_default(&root, vfs));

    let git_cache = GitCache::open(&root).map(Arc::new);

    let cached_result = CachedGraphBuilder::new(&root, config.clone())
        .with_git_cache(git_cache.clone())
        .with_manifest_write(true)
        .with_oid_snapshot(true)
        .build(vfs, &mut ReducerCache::new())?;

    // Extract fields for rebuild support
    let inner = Self {
        result: cached_result.result,
        root,
        config,
        topology: cached_result.topology,
        file_set: cached_result.file_set,
        extension_index: cached_result.extension_index,
        snapshot: cached_result.snapshot,
        reducer_cache: ReducerCache::new(), // fresh for rebuilds
        git_cache,                          // NEW: stored for rebuild blob cache
    };
    // ...
}
```

### Rebuild

`SollInner::rebuild` keeps its current incremental file_set logic but passes `blob_cache`:

```rust
pub fn rebuild(&mut self, changed_files: Vec<PathBuf>, vfs: &dyn Vfs) -> JsGraphResult {
    // ... existing file_set update logic ...

    let input = PipelineInput {
        files: &files,
        root: &self.root,
        topology: &self.topology,
        vfs,
        file_set: Some(&self.file_set),
        extension_index: Some(&self.extension_index),
        cache_validator: None,  // not applicable mid-session
        index_sizes: None,      // not applicable mid-session
        blob_cache: self.git_cache.as_ref().map(|gc| gc.as_ref() as &dyn BlobCache),
        resolved_manifest: None, // not applicable mid-session
        source_hash: None,
    };
    // ... rest unchanged ...
}
```

### New field on `SollInner`

```rust
pub struct SollInner {
    // ... existing fields ...
    /// Git-aware cache for blob lookups. Opened once during build,
    /// reused across rebuilds for content-addressed parse avoidance.
    git_cache: Option<Arc<GitCache>>,
}
```

## Part 3: JestConfig + VitestConfig `find_closest_config` optimization

### Current algorithm

```
For each of 93K files:
  find_closest_config(path, configs):
    dir = parent_dir(path)
    loop:
      configs.iter().find(|c| c.config_dir == dir)  // O(configs)
      walk up directory
```

Complexity: O(files x depth x configs) = O(93,000 x 12 x 1,700) = ~1.9 billion comparisons.

### New algorithm

Build a `HashMap<&str, usize>` mapping config directories to indices before the main loop:

```rust
let config_dir_index: HashMap<&str, usize> = compiled_configs
    .iter()
    .enumerate()
    .map(|(i, c)| (c.config_dir.as_str(), i))
    .collect();
```

Updated `find_closest_config`:

```rust
fn find_closest_config<'a>(
    file_path: &str,
    configs: &'a [CompiledConfig],
    config_dir_index: &HashMap<&str, usize>,
) -> Option<&'a CompiledConfig> {
    let mut pos = file_path.rfind('/');
    loop {
        let dir = match pos {
            Some(p) => &file_path[..p],
            None => "",
        };
        if let Some(&idx) = config_dir_index.get(dir) {
            return Some(&configs[idx]);
        }
        if dir.is_empty() {
            return None;
        }
        pos = dir.rfind('/');
    }
}
```

Complexity: O(files x depth), with O(1) HashMap lookups per directory level. No String allocations — uses `&str` slices into the original file path.

### Applies to all three test runner reducers

All three of `jest_config.rs`, `vitest_config.rs`, and `bun_config.rs` have identical `find_closest_config` implementations. Apply the same fix to all three. Extract a shared helper if desired, but the function is small enough that keeping copies per reducer is acceptable.

### Also optimize the config-skip check

Replace linear scan:
```rust
// Before (O(configs) per file):
if compiled_configs.iter().any(|c| c.config_id == *file_id) { continue; }

// After (O(1)):
let config_ids: FxHashSet<FileId> = compiled_configs.iter().map(|c| c.config_id).collect();
// In loop:
if config_ids.contains(file_id) { continue; }
```

### Expected impact

| Component | Before | After |
|---|---|---|
| find_closest_config lookups | ~1.9B comparisons | ~1.1M lookups |
| String allocations in walk | ~465K | 0 |
| Config-skip check | O(configs) per file | O(1) per file |
| Total JestConfig time | ~2,309ms | ~10ms (estimated) |

## Part 4: Timing unification

### `CachedBuildTiming`

New struct in `crates/graph/src/cached_builder.rs`:

```rust
pub struct CachedBuildTiming {
    pub total_ms: u64,
    pub listing_ms: u64,
    pub diff_ms: u64,
    pub topology_ms: u64,
    pub file_set_ms: u64,
    pub extension_index_ms: u64,
    pub cache_validator_ms: u64,
    pub pipeline_ms: u64,
    pub cache_flush_ms: u64,
    pub build: BuildTiming,        // from FactsPipelineBuilder
    pub parse_timing: ParseTimingProfile,
    pub cache_tier1_hits: u64,
    pub cache_tier2_hits: u64,
    pub cache_misses: u64,
    pub cache_read_us: u64,
    pub cache_write_us: u64,
}
```

CLI's `GraphTiming` becomes a type alias or thin wrapper around `CachedBuildTiming`. The CLI output `Timing` struct (in `output.rs`) converts from `CachedBuildTiming`.

NAPI currently discards `_timing` from the pipeline. With `CachedBuildTiming` available, NAPI can expose timing if desired (future work, not in scope).

## Scope exclusions

- NAPI `rebuild()` does not go through `CachedGraphBuilder` — it keeps its incremental file_set logic. Only the initial `build()` is unified.
- No changes to `build_graph_for_diagnose` — it uses `build_with_attribution` which is a pipeline-level concern.
- No changes to CLI lockfile diffing, output formatting, or `--strict` mode.
- No changes to `--core-only` or `--no-cache` flags — these just configure the builder differently (no git_cache, empty registry).
- NAPI timing exposure is future work.

## Risk

- **soll-graph gains orchestration responsibility** — the crate already owns the pipeline; the cached builder is a natural extension. If it grows too large, it can be split later.
- **Moving code from CLI to graph** — the functions being moved are already generic (no CLI-specific types). The main risk is missing an import or breaking a test. Mitigated by `cargo xtask verify`.
- **Manifest write from NAPI** — NAPI writes manifests after initial build. If NAPI and CLI run concurrently against the same repo, manifest files could race. This is acceptable: manifests are per-commit and content-addressed, so a stale write is harmless (next invocation re-resolves).
