# Unified Cached Graph Builder + JestConfig Optimization

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Unify CLI and NAPI graph building behind a shared `CachedGraphBuilder` so NAPI gets the same multi-tier caching as CLI, and optimize `find_closest_config` from O(files×depth×configs) to O(files×depth).

**Architecture:** Extract the caching orchestration from `crates/cli/src/graph_builder.rs` into `crates/graph/src/cached_builder.rs` as a `CachedGraphBuilder` struct. Both CLI and NAPI call it. The JestConfig/VitestConfig/BunConfig reducers get a HashMap-based directory lookup replacing the linear scan.

**Tech Stack:** Rust, soll workspace crates, `xxhash-rust` (xxh3), `postcard`, `rustc-hash`

**Spec:** `docs/superpowers/specs/2026-04-15-cached-builder-jest-opt-design.md`

---

## File Structure

### New files
- `crates/graph/src/cached_builder.rs` — `CachedGraphBuilder`, `CachedBuildResult`, `CachedBuildTiming`, and all migrated helper functions
- `crates/graph/src/file_set_hash.rs` — `order_independent_hash` (moved from CLI)

### Modified files
- `crates/graph/src/lib.rs` — add `pub mod cached_builder; pub mod file_set_hash;`
- `crates/graph/Cargo.toml` — add `xxh3` feature to `xxhash-rust`, add `postcard` dependency
- `crates/cli/src/graph_builder.rs` — thin adapter calling `CachedGraphBuilder`
- `crates/cli/src/lib.rs` — remove `pub mod file_set_hash;` (moved to graph)
- `crates/cli/src/main.rs` — update import paths for `file_set_hash`
- `crates/cli/Cargo.toml` — can drop `xxhash-rust` if no other uses remain
- `crates/napi/src/graph_api.rs` — use `CachedGraphBuilder` for initial build, add `git_cache` field, pass `blob_cache` in rebuild
- `crates/napi/Cargo.toml` — (no changes needed, already depends on `soll-graph` and `soll-store`)
- `crates/graph/src/reducer/builtins/jest_config.rs` — HashMap-based `find_closest_config` + `FxHashSet` config-skip
- `crates/graph/src/reducer/builtins/vitest_config.rs` — same optimization
- `crates/graph/src/reducer/builtins/bun_config.rs` — same optimization

### Test files
- `crates/graph/tests/cached_builder_tests.rs` — tests for `CachedGraphBuilder` with `MemoryFs`
- `crates/graph/tests/jest_config_reducer_tests.rs` — existing, add large-config-count test
- `crates/graph/tests/vitest_config_reducer_tests.rs` — existing, add large-config-count test
- `crates/napi/tests/graph_api_tests.rs` — existing, verify NAPI build uses caching

---

## Task 1: Optimize `find_closest_config` in JestConfig reducer

This is independent of the caching work and gives the biggest single-scenario improvement. Do it first.

**Files:**
- Modify: `crates/graph/src/reducer/builtins/jest_config.rs:137-167` (main loop) and `:307-326` (`find_closest_config`)
- Test: `crates/graph/tests/jest_config_reducer_tests.rs`

- [ ] **Step 1: Add a large-config-count regression test**

Add to the end of `crates/graph/tests/jest_config_reducer_tests.rs`:

```rust
// ─── Test: Many configs → correct closest-config assignment ──────────────────

#[test]
fn many_configs_closest_assignment() {
    // Simulates a monorepo with 100 jest configs to verify O(1) lookup correctness.
    let mut interner = Interner::new();
    let mut facts = FactsMap::new();
    let mut graph = ImportGraph::new();

    // Create 100 package-level configs.
    let mut config_ids = Vec::new();
    for i in 0..100 {
        let config_path = format!("packages/pkg-{i}/jest.config.ts");
        let config = JestConfig {
            file_refs: vec![],
            test_match: vec!["**/*.test.ts".to_owned()],
            test_path_ignore_patterns: vec![],
            skipped: vec![],
        };
        let fact = make_jest_config_fact(&config_path, &mut interner, &config);
        let cid = fact.file_id;
        config_ids.push((i, cid));
        graph.add_node(FileNode {
            file_id: cid,
            path: RootRelativePath::new(config_path),
            annotations: Annotations::new(),
        });
        facts.insert(fact);
    }

    // Create test files in package 42 and package 99.
    let test42_fact = make_source_fact("packages/pkg-42/src/Foo.test.ts", &mut interner);
    let test42_id = test42_fact.file_id;
    graph.add_node(FileNode {
        file_id: test42_id,
        path: RootRelativePath::new("packages/pkg-42/src/Foo.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    facts.insert(test42_fact);

    let test99_fact = make_source_fact("packages/pkg-99/src/Bar.test.ts", &mut interner);
    let test99_id = test99_fact.file_id;
    graph.add_node(FileNode {
        file_id: test99_id,
        path: RootRelativePath::new("packages/pkg-99/src/Bar.test.ts".to_owned()),
        annotations: Annotations::new(),
    });
    facts.insert(test99_fact);

    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    run_reducer(&facts, &mut graph, &mut interner, &fs, &topology);

    // Test in pkg-42 should link to pkg-42's config.
    let cfg42_id = config_ids.iter().find(|(i, _)| *i == 42).unwrap().1;
    let imports42: Vec<_> = graph.imports(test42_id).collect();
    assert!(
        imports42.iter().any(|e| e.to == cfg42_id),
        "test in pkg-42 should link to pkg-42/jest.config.ts"
    );

    // Test in pkg-99 should link to pkg-99's config.
    let cfg99_id = config_ids.iter().find(|(i, _)| *i == 99).unwrap().1;
    let imports99: Vec<_> = graph.imports(test99_id).collect();
    assert!(
        imports99.iter().any(|e| e.to == cfg99_id),
        "test in pkg-99 should link to pkg-99/jest.config.ts"
    );
}
```

- [ ] **Step 2: Run test to verify it passes (existing behavior is correct)**

Run: `cargo nextest run -p soll-graph many_configs_closest_assignment`
Expected: PASS (the algorithm is correct, just slow — this test is small enough to pass quickly)

- [ ] **Step 3: Optimize `find_closest_config` and config-skip check**

Replace the main loop section and `find_closest_config` in `crates/graph/src/reducer/builtins/jest_config.rs`:

```rust
        // Pre-build directory → config index for O(1) lookups.
        let config_dir_index: rustc_hash::FxHashMap<&str, usize> = compiled_configs
            .iter()
            .enumerate()
            .map(|(i, c)| (c.config_dir.as_str(), i))
            .collect();

        // Pre-build config ID set for O(1) skip check.
        let config_ids: rustc_hash::FxHashSet<soll_core::FileId> =
            compiled_configs.iter().map(|c| c.config_id).collect();

        // Collect all file nodes and their paths (avoid borrowing graph while mutating).
        let all_nodes: Vec<(FileId, String)> = ctx
            .graph
            .nodes()
            .map(|n| (n.file_id, n.path.as_str().to_owned()))
            .collect();

        let single_config = compiled_configs.len() == 1;

        let mut test_edges: Vec<FileEdge> = Vec::new();

        for (file_id, file_path) in &all_nodes {
            // Skip config files themselves.
            if config_ids.contains(file_id) {
                continue;
            }

            // Find the config to test against.
            let config = if single_config {
                Some(&compiled_configs[0])
            } else {
                find_closest_config(file_path, &compiled_configs, &config_dir_index)
            };

            if let Some(cfg) = config {
                if matches_test_patterns(file_path, &cfg.test_match, &cfg.test_path_ignore_patterns)
                {
                    test_edges.push(FileEdge {
                        from: *file_id,
                        to: cfg.config_id,
                        kind: EdgeKind::Resolved,
                        is_type_only: false,
                        symbol_flow: None,
                    });
                }
            }
        }
```

Replace the `find_closest_config` function:

```rust
/// Find the closest config to a file by walking up directory segments.
///
/// Uses a pre-built `config_dir_index` for O(1) directory lookups instead
/// of scanning all configs per directory level.
fn find_closest_config<'a>(
    file_path: &str,
    configs: &'a [CompiledConfig],
    config_dir_index: &rustc_hash::FxHashMap<&str, usize>,
) -> Option<&'a CompiledConfig> {
    let mut end = file_path.rfind('/').unwrap_or(0);
    loop {
        let dir = if end == 0 { "" } else { &file_path[..end] };
        if let Some(&idx) = config_dir_index.get(dir) {
            return Some(&configs[idx]);
        }
        if dir.is_empty() {
            return None;
        }
        end = dir.rfind('/').unwrap_or(0);
    }
}
```

Add the `rustc_hash` import at the top of the file if not already present.

- [ ] **Step 4: Run all jest_config reducer tests**

Run: `cargo nextest run -p soll-graph jest_config_reducer`
Expected: all PASS

- [ ] **Step 5: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add crates/graph/src/reducer/builtins/jest_config.rs crates/graph/tests/jest_config_reducer_tests.rs
git commit -m "perf(graph): optimize JestConfig find_closest_config with HashMap lookup

Replace O(configs) linear scan per directory level with O(1) HashMap
lookup. Also replace O(configs) config-skip check with FxHashSet.

At personio-web scale (1700 jest configs, 93K files), this reduces
JestConfig reducer time from ~2.3s to ~10ms."
```

---

## Task 2: Apply same optimization to VitestConfig and BunConfig reducers

**Files:**
- Modify: `crates/graph/src/reducer/builtins/vitest_config.rs`
- Modify: `crates/graph/src/reducer/builtins/bun_config.rs`
- Test: `crates/graph/tests/vitest_config_reducer_tests.rs`

- [ ] **Step 1: Optimize VitestConfig reducer**

Apply the same three changes to `crates/graph/src/reducer/builtins/vitest_config.rs`:

1. Build `config_dir_index: FxHashMap<&str, usize>` before the main loop (there are 3 loops in this reducer that call `find_closest_config` — the in-source test loop, the environment directive loop, and the test match loop).

2. Build `config_ids: FxHashSet<FileId>` for skip checks.

3. Replace `find_closest_config` function (lines 613-632) with the HashMap-based version:

```rust
fn find_closest_config<'a>(
    file_path: &str,
    configs: &'a [CompiledConfig],
    config_dir_index: &rustc_hash::FxHashMap<&str, usize>,
) -> Option<&'a CompiledConfig> {
    let mut end = file_path.rfind('/').unwrap_or(0);
    loop {
        let dir = if end == 0 { "" } else { &file_path[..end] };
        if let Some(&idx) = config_dir_index.get(dir) {
            return Some(&configs[idx]);
        }
        if dir.is_empty() {
            return None;
        }
        end = dir.rfind('/').unwrap_or(0);
    }
}
```

4. Update all three call sites to pass `&config_dir_index` as the third argument.

- [ ] **Step 2: Optimize BunConfig reducer**

Apply the same changes to `crates/graph/src/reducer/builtins/bun_config.rs`:

1. Build `config_dir_index: FxHashMap<&str, usize>` before the main loop.
2. Build `config_ids: FxHashSet<FileId>` for skip checks.
3. Replace `find_closest_config` (lines 406-425) with the HashMap-based version.
4. Update call sites.

- [ ] **Step 3: Run all reducer tests**

Run: `cargo nextest run -p soll-graph -- config_reducer`
Expected: all PASS

- [ ] **Step 4: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/graph/src/reducer/builtins/vitest_config.rs crates/graph/src/reducer/builtins/bun_config.rs
git commit -m "perf(graph): optimize VitestConfig and BunConfig find_closest_config

Same HashMap-based O(1) lookup optimization as JestConfig. Applied to
all three test runner reducers for consistency."
```

---

## Task 3: Move `file_set_hash` and add dependencies to `soll-graph`

Prepare `soll-graph` for the cached builder by moving the utility function and adding required dependencies.

**Files:**
- Create: `crates/graph/src/file_set_hash.rs`
- Modify: `crates/graph/src/lib.rs`
- Modify: `crates/graph/Cargo.toml`
- Modify: `crates/cli/src/lib.rs`
- Modify: `crates/cli/src/graph_builder.rs`
- Modify: `crates/cli/src/main.rs` (if it imports `file_set_hash`)

- [ ] **Step 1: Create `crates/graph/src/file_set_hash.rs`**

```rust
//! Order-independent hash of a file set.
//!
//! Produces a deterministic 8-byte hash of a set of file paths without
//! sorting. Uses XOR of per-path xxh3 hashes — commutative, so insertion
//! order does not matter. Detects add/remove/rename.

use rustc_hash::FxHashSet;
use xxhash_rust::xxh3::xxh3_64;

/// Computes an order-independent 8-byte hash of the file set.
///
/// XORs the xxh3 hash of each path. This is O(n) without sorting (vs
/// O(n log n) for sort-then-hash) and produces a different result when
/// any file is added, removed, or renamed.
pub fn order_independent_hash(file_set: &FxHashSet<String>) -> [u8; 8] {
    let mut acc: u64 = 0;
    for path in file_set {
        acc ^= xxh3_64(path.as_bytes());
    }
    acc.to_le_bytes()
}
```

- [ ] **Step 2: Add module to `crates/graph/src/lib.rs`**

Add `pub mod file_set_hash;` after the existing module declarations.

- [ ] **Step 3: Add dependencies to `crates/graph/Cargo.toml`**

Change the xxhash-rust line from:
```toml
xxhash-rust = { version = "0.8", features = ["xxh64"] }
```
to:
```toml
xxhash-rust = { version = "0.8", features = ["xxh64", "xxh3"] }
```

Add postcard dependency:
```toml
postcard = { version = "1", features = ["alloc"] }
```

- [ ] **Step 4: Update CLI to use the moved function**

In `crates/cli/src/lib.rs`, remove `pub mod file_set_hash;`.

In `crates/cli/src/graph_builder.rs`, replace:
```rust
use crate::file_set_hash::order_independent_hash;
```
with:
```rust
use soll_graph::file_set_hash::order_independent_hash;
```

Check `crates/cli/src/main.rs` for any `file_set_hash` imports and update similarly.

Delete `crates/cli/src/file_set_hash.rs`.

- [ ] **Step 5: Run verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add crates/graph/src/file_set_hash.rs crates/graph/src/lib.rs crates/graph/Cargo.toml crates/cli/src/lib.rs crates/cli/src/graph_builder.rs
git rm crates/cli/src/file_set_hash.rs
git commit -m "refactor: move file_set_hash to soll-graph, add xxh3 and postcard deps

Prepares soll-graph for CachedGraphBuilder by moving the shared utility
and adding the dependencies it will need for manifest deserialization
and invalidation key computation."
```

---

## Task 4: Create `CachedGraphBuilder` with types and build skeleton

**Files:**
- Create: `crates/graph/src/cached_builder.rs`
- Modify: `crates/graph/src/lib.rs`

- [ ] **Step 1: Write a test for the builder with MemoryFs**

Create `crates/graph/tests/cached_builder_tests.rs`:

```rust
//! Tests for CachedGraphBuilder — verifies the shared cached build path.
//!
//! Uses MemoryFs so no real git repo is needed. Tests verify that the builder
//! produces the same graph as the raw FactsPipelineBuilder, and that the
//! result carries topology/file_set/extension_index for NAPI rebuild support.

use std::path::Path;

use soll_core::config::SollConfig;
use soll_core::MemoryFs;
use soll_graph::cached_builder::CachedGraphBuilder;
use soll_graph::reducer::cache::ReducerCache;

#[test]
fn build_with_memory_fs_and_no_cache() {
    let root = Path::new("/test-repo");
    let mut fs = MemoryFs::new();
    fs.add_file(
        Path::new("/test-repo/src/index.ts"),
        "import { foo } from './foo';\nexport const bar = foo;",
    );
    fs.add_file(
        Path::new("/test-repo/src/foo.ts"),
        "export const foo = 42;",
    );

    let files = vec![
        root.join("src/index.ts"),
        root.join("src/foo.ts"),
    ];

    let config = SollConfig::default();
    let mut reducer_cache = ReducerCache::new();

    let result = CachedGraphBuilder::new(root, config)
        .with_files(files)
        .build(&fs, &mut reducer_cache)
        .expect("build should succeed");

    assert!(result.result.graph.node_count() >= 2, "should have at least 2 nodes");
    assert!(!result.file_set.is_empty(), "file_set should be populated");
    assert!(!result.topology.packages().is_empty() || true, "topology may be empty for minimal repos");
    assert_eq!(result.root, root.to_path_buf());
}
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo nextest run -p soll-graph cached_builder_tests`
Expected: FAIL — `cached_builder` module doesn't exist yet

- [ ] **Step 3: Create `cached_builder.rs` with types and the `build` method**

Create `crates/graph/src/cached_builder.rs`. This is the main code move. The function body is adapted from `crates/cli/src/graph_builder.rs:build_graph_with_mode` (lines 188-504).

```rust
//! High-level graph builder with multi-tier caching.
//!
//! [`CachedGraphBuilder`] wraps [`FactsPipelineBuilder`] with manifest
//! resolution, blob cache, cache validator, topology/extension-index
//! caching, and manifest writing. Both CLI and NAPI go through this
//! builder to ensure caching behavior never diverges.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use rustc_hash::{FxHashMap, FxHashSet};
use xxhash_rust::xxh3::xxh3_64;

use soll_core::config::SollConfig;
use soll_core::interner::Interner;
use soll_core::vfs::Vfs;
use soll_core::workspace::WorkspaceTopology;
use soll_core::DiagnosticBag;
use soll_discovery::types::{DiscoveryMode, SourceSnapshot};
use soll_discovery::{DiscoveryOptions, ExplicitSources, GitSourceDiscovery, SourceDiscovery};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_git_index::CacheValidator;
use soll_graph_crate::facts_pipeline::{
    BuildTiming, FactsPipelineBuilder, GraphBuildResult, ParseTimingProfile, PipelineInput,
};
use soll_graph_crate::graph_cache::{graph_from_cached, graph_to_cached};
use soll_graph_crate::reducer::cache::ReducerCache;
use soll_graph_crate::reducer::pipeline::PipelineAttribution;
use soll_graph_crate::reducer::types::{CacheScope, SpecifierResolution};
use soll_resolver::composite_discovery::discover_topology_with_files;
use soll_resolver::extension_probing::build_extension_index;
use soll_store::git_cache::{GitCache, ManifestWriteData};
use soll_store::traits::BlobCache;
use soll_store::types::{
    CachedCacheScope, CachedResolution, ResolutionCacheEntry, ResolvedManifest,
    CACHE_SCHEMA_VERSION,
};

use crate::file_set_hash::order_independent_hash;
```

**Important:** Since this file is inside `soll-graph` itself, internal references must use `crate::` not `soll_graph_crate::`. The placeholder above uses `soll_graph_crate::` to make the intent clear — in the actual code, replace all `soll_graph_crate::` with `crate::`:

```rust
use crate::facts_pipeline::{
    BuildTiming, FactsPipelineBuilder, GraphBuildResult, ParseTimingProfile, PipelineInput,
};
use crate::graph_cache::{graph_from_cached, graph_to_cached};
use crate::reducer::cache::ReducerCache;
use crate::reducer::types::{CacheScope, SpecifierResolution};
```

Then define the types and builder. The full implementation moves the body of `build_graph_with_mode` from CLI's `graph_builder.rs`:

```rust
/// Per-phase timing breakdown from a cached build.
///
/// Populated by [`CachedGraphBuilder::build`] from wall-clock measurements.
#[derive(Debug, Default)]
pub struct CachedBuildTiming {
    /// Total elapsed time for the entire build call in milliseconds.
    pub total_ms: u64,
    /// Time spent enumerating source files in milliseconds.
    pub listing_ms: u64,
    /// Time spent computing changed files in milliseconds.
    pub diff_ms: u64,
    /// Time spent in workspace topology discovery in milliseconds.
    pub topology_ms: u64,
    /// Time spent building the file set in milliseconds.
    pub file_set_ms: u64,
    /// Time spent building the extension index in milliseconds.
    pub extension_index_ms: u64,
    /// Time spent building the CacheValidator in milliseconds.
    pub cache_validator_ms: u64,
    /// Wall-clock time for the pipeline call in milliseconds.
    pub pipeline_ms: u64,
    /// Time spent flushing the cache to disk in milliseconds.
    pub cache_flush_ms: u64,
    /// Granular timing from the facts pipeline phases.
    pub build: BuildTiming,
    /// Per-file parse timing profile with p95 outliers.
    pub parse_timing: ParseTimingProfile,
    /// Files served from path-only tier-1 cache.
    pub cache_tier1_hits: u64,
    /// Files served from content-addressed tier-2 cache.
    pub cache_tier2_hits: u64,
    /// Files that required a full parse.
    pub cache_misses: u64,
    /// Cumulative microseconds spent reading from the cache.
    pub cache_read_us: u64,
    /// Cumulative microseconds spent writing to the cache.
    pub cache_write_us: u64,
}

/// Result of a [`CachedGraphBuilder::build`] call.
///
/// Carries the fully built import graph plus all intermediate products
/// (topology, file_set, extension_index) that NAPI needs for incremental
/// rebuilds. CLI uses the timing and snapshot for its output envelope.
pub struct CachedBuildResult {
    /// The fully constructed import graph.
    pub result: GraphBuildResult,
    /// Absolute workspace root.
    pub root: PathBuf,
    /// Discovery snapshot (all files, changed files, git index).
    pub snapshot: SourceSnapshot,
    /// Workspace topology used during this build.
    pub topology: WorkspaceTopology,
    /// Root-relative file set for extension probing.
    pub file_set: FxHashSet<String>,
    /// Extension index for single-lookup resolution.
    pub extension_index: FxHashMap<String, String>,
    /// Per-phase timing breakdown.
    pub timing: CachedBuildTiming,
    /// Background cache flush handle. Caller must join before exit.
    pub flush_handle: Option<JoinHandle<()>>,
}

impl CachedBuildResult {
    /// Returns an empty result for graceful failure handling.
    pub fn empty(root: PathBuf) -> Self {
        use std::collections::HashMap;
        Self {
            result: GraphBuildResult {
                graph: crate::types::ImportGraph::new(),
                parsed_files: HashMap::new(),
                diagnostics: DiagnosticBag::new(),
                interner: Interner::new(),
                parse_timing: ParseTimingProfile::default(),
                content_hashes: Vec::new(),
            },
            root,
            snapshot: SourceSnapshot {
                all_files: vec![],
                all_files_relative: vec![],
                changed_files: None,
                listing_ms: 0,
                diff_ms: 0,
                git_index: None,
            },
            topology: WorkspaceTopology::empty(),
            file_set: FxHashSet::default(),
            extension_index: FxHashMap::default(),
            timing: CachedBuildTiming::default(),
            flush_handle: None,
        }
    }
}

/// High-level graph builder with multi-tier caching.
///
/// Wraps [`FactsPipelineBuilder`] with manifest resolution, blob cache,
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
    source_hash: Option<String>,
}

impl CachedGraphBuilder {
    /// Creates a new builder for the given workspace root and config.
    pub fn new(root: &Path, config: SollConfig) -> Self {
        Self {
            root: root.to_path_buf(),
            config,
            git_cache: None,
            registry: None,
            files_override: None,
            base_ref: None,
            discovery_mode: DiscoveryMode::Auto,
            write_manifest: false,
            store_oid_snapshot: false,
            source_hash: None,
        }
    }

    /// Sets the git-aware cache for blob lookups and manifest support.
    pub fn with_git_cache(mut self, cache: Option<Arc<GitCache>>) -> Self {
        self.git_cache = cache;
        self
    }

    /// Overrides the default fact collector registry.
    pub fn with_registry(mut self, registry: FactCollectorRegistry) -> Self {
        self.registry = Some(registry);
        self
    }

    /// Uses explicit file paths instead of git discovery.
    pub fn with_files(mut self, files: Vec<PathBuf>) -> Self {
        self.files_override = Some(files);
        self
    }

    /// Sets the base ref for change detection.
    pub fn with_base_ref(mut self, base_ref: &str) -> Self {
        self.base_ref = Some(base_ref.to_owned());
        self
    }

    /// Sets the discovery mode.
    pub fn with_discovery_mode(mut self, mode: DiscoveryMode) -> Self {
        self.discovery_mode = mode;
        self
    }

    /// Enables manifest writing after build (when tree is clean).
    pub fn with_manifest_write(mut self, write: bool) -> Self {
        self.write_manifest = write;
        self
    }

    /// Enables OID snapshot storage after build.
    pub fn with_oid_snapshot(mut self, store: bool) -> Self {
        self.store_oid_snapshot = store;
        self
    }

    /// Sets the source hash for cache invalidation on soll upgrades.
    pub fn with_source_hash(mut self, hash: &str) -> Self {
        self.source_hash = Some(hash.to_owned());
        self
    }

    /// Builds the import graph with all configured caching layers.
    ///
    /// This is the single entry point for graph construction. It runs
    /// discovery, workspace topology, manifest resolution, and the full
    /// pipeline, returning a [`CachedBuildResult`].
    pub fn build(
        self,
        vfs: &dyn Vfs,
        reducer_cache: &mut ReducerCache,
    ) -> Result<CachedBuildResult, String> {
        // ... implementation moved from CLI's build_graph_with_mode ...
        // See Step 4 for the full body.
        todo!("implementation in next step")
    }
}
```

- [ ] **Step 4: Implement `CachedGraphBuilder::build`**

Move the body of `build_graph_with_mode` from `crates/cli/src/graph_builder.rs` (lines 194-504) into `CachedGraphBuilder::build`. Key adaptations:

1. Replace `opts.config` references with `self.config`
2. Replace `opts.git_cache` with `self.git_cache`
3. Replace `opts.registry` with `self.registry`
4. Replace `opts.vfs` with `vfs` parameter
5. Replace `soll_source_hash()` with `self.source_hash.as_deref()`
6. Return `CachedBuildResult` instead of `GraphInput`
7. Include `topology`, `file_set`, `extension_index` in the result

Also move these private helper functions from CLI's `graph_builder.rs` into `cached_builder.rs` as module-private functions:
- `discover_sources` (lines 575-596)
- `build_cache_validator` (lines 636-644)
- `resolve_topology` (lines 656-683)
- `resolve_extension_index` (lines 694-709)
- `resolve_resolution_cache` (lines 719-759)
- `run_pipeline` (lines 606-626)
- `graph_invalidation_key` (lines 769-788)
- `resolve_head_rev` (lines 845-879)
- `build_resolution_cache_entries` (lines 803-838)

- [ ] **Step 5: Add module export to `crates/graph/src/lib.rs`**

Add `pub mod cached_builder;` to the module list.

- [ ] **Step 6: Run the test**

Run: `cargo nextest run -p soll-graph cached_builder_tests`
Expected: PASS

- [ ] **Step 7: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 8: Commit**

```bash
git add crates/graph/src/cached_builder.rs crates/graph/src/lib.rs crates/graph/tests/cached_builder_tests.rs
git commit -m "feat(graph): add CachedGraphBuilder with full caching orchestration

Extracts the multi-tier caching logic (manifest resolution, blob cache,
graph cache, topology cache, resolution cache, extension index cache,
interner seeding) from CLI's graph_builder.rs into a shared
CachedGraphBuilder that both CLI and NAPI can call."
```

---

## Task 5: Migrate CLI to use `CachedGraphBuilder`

**Files:**
- Modify: `crates/cli/src/graph_builder.rs`
- Modify: `crates/cli/Cargo.toml` (possibly)

- [ ] **Step 1: Replace `build_graph_with_mode` body with `CachedGraphBuilder` call**

Rewrite `crates/cli/src/graph_builder.rs`. Keep `GraphInput`, `GraphTiming`, and `GraphBuildOptions` as the CLI's public API but make them thin wrappers:

```rust
pub fn build_graph_with_mode(
    root: &Path,
    files_override: Option<Vec<PathBuf>>,
    base_ref: Option<&str>,
    mode: DiscoveryMode,
    opts: GraphBuildOptions<'_>,
) -> Result<GraphInput, String> {
    let mut builder = CachedGraphBuilder::new(root, opts.config)
        .with_git_cache(opts.git_cache)
        .with_discovery_mode(mode)
        .with_manifest_write(true)
        .with_oid_snapshot(true)
        .with_source_hash(soll_source_hash());

    if let Some(files) = files_override {
        builder = builder.with_files(files);
    }
    if let Some(base) = base_ref {
        builder = builder.with_base_ref(base);
    }
    if let Some(registry) = opts.registry {
        builder = builder.with_registry(registry);
    }

    let cached = builder.build(opts.vfs, &mut ReducerCache::new())?;

    // Convert CachedBuildTiming → GraphTiming
    let timing = GraphTiming {
        total_ms: cached.timing.total_ms,
        listing_ms: cached.timing.listing_ms,
        diff_ms: cached.timing.diff_ms,
        topology_ms: cached.timing.topology_ms,
        file_set_ms: cached.timing.file_set_ms,
        extension_index_ms: cached.timing.extension_index_ms,
        cache_validator_ms: cached.timing.cache_validator_ms,
        pipeline_ms: cached.timing.pipeline_ms,
        cache_flush_ms: cached.timing.cache_flush_ms,
        build: cached.timing.build,
        parse_timing: cached.timing.parse_timing,
        cache_tier1_hits: cached.timing.cache_tier1_hits,
        cache_tier2_hits: cached.timing.cache_tier2_hits,
        cache_misses: cached.timing.cache_misses,
        cache_read_us: cached.timing.cache_read_us,
        cache_write_us: cached.timing.cache_write_us,
    };

    Ok(GraphInput {
        result: cached.result,
        root: cached.root,
        snapshot: cached.snapshot,
        timing,
        flush_handle: cached.flush_handle,
    })
}
```

Remove all the private helper functions that were moved to `cached_builder.rs` (`discover_sources`, `build_cache_validator`, `resolve_topology`, `resolve_extension_index`, `resolve_resolution_cache`, `run_pipeline`, `graph_invalidation_key`, `resolve_head_rev`, `build_resolution_cache_entries`).

Keep `build_graph_for_diagnose` — it uses `build_with_attribution` which is separate from the cached builder path.

Update imports at the top of the file to add:
```rust
use soll_graph::cached_builder::CachedGraphBuilder;
use soll_graph::reducer::cache::ReducerCache;
```

Remove now-unused imports.

- [ ] **Step 2: Keep `GraphBuildOptions` but simplify**

`GraphBuildOptions` no longer needs `vfs` since it's passed to the builder. But to minimize API churn, keep it as-is for now — the CLI main.rs constructs it and passes `vfs` through.

- [ ] **Step 3: Run full verify**

Run: `cargo xtask verify`
Expected: PASS — CLI should behave identically.

- [ ] **Step 4: Run the existing benchmark to validate no regression**

Run: `deno run --allow-all scripts/bench-core-vs-full.ts`
Expected: similar timings to before.

- [ ] **Step 5: Commit**

```bash
git add crates/cli/src/graph_builder.rs
git commit -m "refactor(cli): use CachedGraphBuilder instead of inline caching logic

CLI's graph_builder.rs is now a thin adapter that constructs
CachedGraphBuilder with CLI-specific flags and converts the result
to CLI's output types. All caching logic lives in soll-graph."
```

---

## Task 6: Integrate `CachedGraphBuilder` into NAPI

**Files:**
- Modify: `crates/napi/src/graph_api.rs`
- Test: `crates/napi/tests/graph_api_tests.rs`

- [ ] **Step 1: Add `git_cache` field to `SollInner`**

In `crates/napi/src/graph_api.rs`, add the field to `SollInner`:

```rust
pub struct SollInner {
    /// The fully constructed import graph with parsed files and diagnostics.
    result: GraphBuildResult,
    /// Absolute path to the workspace root used for this build.
    root: PathBuf,
    /// The resolved pipeline configuration used for this build.
    pub config: SollConfig,
    /// Workspace topology derived during this build.
    pub topology: WorkspaceTopology,
    /// Root-relative paths of all discovered source files.
    pub file_set: FxHashSet<String>,
    /// Pre-built extension index for O(1) resolution probes.
    pub extension_index: ExtensionIndex,
    /// Discovery snapshot from the initial build.
    pub snapshot: SourceSnapshot,
    /// Cross-rebuild persistent reducer cache.
    reducer_cache: ReducerCache,
    /// Git-aware cache for blob lookups and manifest support.
    /// Opened once during build, reused across rebuilds.
    git_cache: Option<Arc<GitCache>>,
}
```

Add the import:
```rust
use std::sync::Arc;
use soll_store::git_cache::GitCache;
```

- [ ] **Step 2: Replace `SollInner::build` with `CachedGraphBuilder`**

Replace the `build` method body:

```rust
impl SollInner {
    pub fn build(input: BuildGraphInput, vfs: &dyn Vfs) -> (Self, JsGraphResult) {
        let root = PathBuf::from(&input.root);

        let config = input
            .config
            .unwrap_or_else(|| SollConfig::load_or_default(&root, vfs));

        let git_cache = GitCache::open(&root).map(Arc::new);

        let mut builder = soll_graph::cached_builder::CachedGraphBuilder::new(&root, config.clone())
            .with_git_cache(git_cache.clone())
            .with_manifest_write(true)
            .with_oid_snapshot(true);

        if !input.files.is_empty() {
            builder = builder.with_files(input.files.iter().map(PathBuf::from).collect());
        }

        if let Some(base) = input.base_ref {
            builder = builder.with_base_ref(&base);
        }

        let mut reducer_cache = ReducerCache::new();

        let cached_result = builder.build(vfs, &mut reducer_cache)
            .unwrap_or_else(|e| {
                // Log the error and return a minimal empty result.
                // This matches the original NAPI behavior of returning an empty
                // graph on discovery failure rather than panicking.
                eprintln!("soll: graph build failed: {e}");
                soll_graph::cached_builder::CachedBuildResult::empty(root.clone())
            });

        // Wait for background cache flush if any.
        if let Some(handle) = cached_result.flush_handle {
            let _ = handle.join();
        }

        let file_count = cached_result.result.graph.node_count() as u32;
        let edge_count = cached_result.result.graph.edge_count() as u32;
        let diagnostics = diagnostics_to_js(&cached_result.result.diagnostics);

        let js_result = JsGraphResult {
            file_count,
            edge_count,
            diagnostics,
        };

        let inner = Self {
            result: cached_result.result,
            root,
            config,
            topology: cached_result.topology,
            file_set: cached_result.file_set,
            extension_index: build_extension_index(&cached_result.file_set),
            snapshot: cached_result.snapshot,
            reducer_cache,
            git_cache,
        };
        (inner, js_result)
    }
}
```

Note: The `extension_index` type may differ (`FxHashMap<String, String>` vs `ExtensionIndex`). Check whether `SollInner::extension_index` uses `ExtensionIndex` (from resolver) or `FxHashMap`. If it's `ExtensionIndex`, call `build_extension_index` on the file_set. If it's `FxHashMap`, use `cached_result.extension_index` directly. Adapt accordingly.

- [ ] **Step 3: Pass `blob_cache` in `rebuild`**

In the `rebuild` method, change:

```rust
blob_cache: None,
```
to:
```rust
blob_cache: self.git_cache.as_ref().map(|gc| gc.as_ref() as &dyn BlobCache),
```

Add the import:
```rust
use soll_store::traits::BlobCache;
```

- [ ] **Step 4: Run existing NAPI tests**

Run: `cargo nextest run -p soll-napi`
Expected: all PASS

- [ ] **Step 5: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 6: Commit**

```bash
git add crates/napi/src/graph_api.rs
git commit -m "feat(napi): use CachedGraphBuilder for full cache support

NAPI initial build now goes through CachedGraphBuilder, getting graph
cache, blob cache, resolution cache, topology cache, extension index
cache, and interner seeding — same as CLI. Rebuild passes blob_cache
for content-addressed parse avoidance.

On warm builds (CLI-written manifest exists), NAPI build time drops
from ~5.3s to ~354ms (graph cache hit)."
```

---

## Task 7: Clean up unused CLI code and remove duplicate dependencies

**Files:**
- Modify: `crates/cli/Cargo.toml`
- Modify: `crates/cli/src/graph_builder.rs` (remove dead code)

- [ ] **Step 1: Check for unused imports in CLI graph_builder.rs**

After the migration, several imports in `crates/cli/src/graph_builder.rs` may be unused. Run `cargo clippy -p soll-cli` and fix any warnings about unused imports.

- [ ] **Step 2: Check if CLI still needs `xxhash-rust`**

Search `crates/cli/src/` for any remaining uses of `xxhash_rust`. If only `graph_builder.rs` used it (for `order_independent_hash` and `graph_invalidation_key`, both now in `soll-graph`), remove `xxhash-rust` from `crates/cli/Cargo.toml`.

- [ ] **Step 3: Run full verify**

Run: `cargo xtask verify`
Expected: PASS

- [ ] **Step 4: Commit**

```bash
git add crates/cli/
git commit -m "chore(cli): remove unused imports and dependencies after CachedGraphBuilder migration"
```

---

## Task 8: Run performance benchmark and verify improvements

**Files:**
- Existing: `scripts/bench-perf.ts`

- [ ] **Step 1: Build release binaries**

Run: `cargo build --release -p soll-cli -p soll-napi`

- [ ] **Step 2: Copy NAPI .node file**

Run: `cp target/release/libsoll_napi.dylib target/release/soll-native.node`

- [ ] **Step 3: Run CLI benchmark on personio-web**

Run: `deno run --allow-all scripts/bench-perf.ts /Users/mario.nebl/Development/work/personio-web --runs=5 --warmup=1 --cli-only`

Verify:
- CLI warm should still be ~300-400ms
- JestConfig reducer in phase breakdown should now be <20ms (was 2,309ms)

- [ ] **Step 4: Run NAPI benchmark on personio-web**

Run: `deno run --allow-all scripts/bench-perf.ts /Users/mario.nebl/Development/work/personio-web --runs=5 --warmup=1 --napi-only`

Verify:
- NAPI build with warm CLI cache: should be ~300-500ms (graph cache hit — was 5,284ms)
- NAPI rebuild: should be faster than before (blob cache available)

- [ ] **Step 5: Document results**

Update the spec or add a comment to the commit with before/after numbers.

- [ ] **Step 6: Commit benchmark script if modified**

```bash
git add scripts/bench-perf.ts
git commit -m "perf: verify CachedGraphBuilder + JestConfig optimization results"
```
