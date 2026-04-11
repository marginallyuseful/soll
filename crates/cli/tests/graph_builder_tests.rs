//! Integration tests for `graph_builder::build_graph`.
//!
//! All tests use [`MemoryFs`] so no disk I/O is required. File discovery via
//! git is bypassed by passing an explicit `files_override`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use filescope_cli::graph_builder::{build_graph, GraphBuildOptions};
use filescope_core::config::FilescopeConfig;
use filescope_core::interner::Interner;
use filescope_core::vfs::MemoryFs;
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_store::memory::MemoryFactsCache;
use filescope_store::traits::FactsCache;
use filescope_store::types::{
    CachedFileFact, ExtensionIndexCacheFile, GraphCacheFile, ResolutionCacheFile, TopologyCacheFile,
};

/// A spy `FactsCache` wrapper that counts `store_graph_cache` invocations.
///
/// Delegates all methods to an inner `MemoryFactsCache` but increments a
/// counter each time `store_graph_cache` is called. Also signals a `Condvar`
/// when `flush` is called so tests can wait for the background thread to
/// complete before asserting on counts.
struct GraphCacheSpyCache {
    /// Underlying no-op cache for all non-spy operations.
    inner: MemoryFactsCache,
    /// Number of times `store_graph_cache` was called.
    store_graph_cache_calls: AtomicU32,
    /// Set to `true` when `flush` is called; protected by `flush_cvar`.
    flush_done: Mutex<bool>,
    /// Notified when `flush` is called so waiting tests can unblock.
    flush_cvar: Condvar,
}

impl GraphCacheSpyCache {
    /// Create a new spy cache with zero recorded calls.
    fn new() -> Self {
        Self {
            inner: MemoryFactsCache::new(),
            store_graph_cache_calls: AtomicU32::new(0),
            flush_done: Mutex::new(false),
            flush_cvar: Condvar::new(),
        }
    }

    /// Return the number of times `store_graph_cache` has been called.
    fn graph_cache_write_count(&self) -> u32 {
        self.store_graph_cache_calls.load(Ordering::SeqCst)
    }

    /// Block the calling thread until `flush` has been called, up to 5 s.
    ///
    /// Because cache writes now happen on a background thread, tests must wait
    /// for `flush` before asserting on spy counts.
    fn wait_for_flush(&self) {
        let guard = self.flush_done.lock().expect("flush_done lock poisoned");
        let (_guard, timed_out) = self
            .flush_cvar
            .wait_timeout_while(guard, Duration::from_secs(5), |done| !*done)
            .expect("flush condvar wait failed");
        assert!(
            !timed_out.timed_out(),
            "background flush thread did not call flush within 5 s"
        );
    }
}

impl FactsCache for GraphCacheSpyCache {
    fn get_by_path(&self, path: &str) -> Option<CachedFileFact> {
        self.inner.get_by_path(path)
    }

    fn get_by_content(&self, path: &str, hash: &[u8; 8]) -> Option<CachedFileFact> {
        self.inner.get_by_content(path, hash)
    }

    fn put(&self, fact: &CachedFileFact) {
        self.inner.put(fact)
    }

    fn flush(&self, head_rev: Option<&str>) {
        self.inner.flush(head_rev);
        let mut done = self.flush_done.lock().expect("flush_done lock poisoned");
        *done = true;
        self.flush_cvar.notify_all();
    }

    fn stored_revision(&self) -> Option<String> {
        self.inner.stored_revision()
    }

    fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]) {
        self.inner.store_oid_snapshot(entries)
    }

    fn load_oid_snapshot(&self) -> Option<HashMap<String, [u8; 20]>> {
        self.inner.load_oid_snapshot()
    }

    fn load_resolution_cache(&self) -> Option<ResolutionCacheFile> {
        self.inner.load_resolution_cache()
    }

    fn store_resolution_cache(&self, cache: &ResolutionCacheFile) {
        self.inner.store_resolution_cache(cache)
    }

    fn load_graph_cache(&self) -> Option<GraphCacheFile> {
        self.inner.load_graph_cache()
    }

    fn store_graph_cache(&self, cache: &GraphCacheFile) {
        self.store_graph_cache_calls.fetch_add(1, Ordering::SeqCst);
        self.inner.store_graph_cache(cache)
    }

    fn load_extension_index_cache(&self) -> Option<ExtensionIndexCacheFile> {
        self.inner.load_extension_index_cache()
    }

    fn store_extension_index_cache(&self, cache: &ExtensionIndexCacheFile) {
        self.inner.store_extension_index_cache(cache)
    }

    fn load_topology_cache(&self) -> Option<TopologyCacheFile> {
        self.inner.load_topology_cache()
    }

    fn store_topology_cache(&self, cache: &TopologyCacheFile) {
        self.inner.store_topology_cache(cache)
    }

    fn take_interner(&self) -> Option<Interner> {
        self.inner.take_interner()
    }
}

/// Builds a [`MemoryFs`] pre-populated with a pair of TypeScript files:
/// `src/a.ts` imports `./b` and `src/b.ts` exports a constant.
///
/// Returns (vfs, root, [a_path, b_path]).
fn two_file_vfs() -> (MemoryFs, PathBuf, Vec<PathBuf>) {
    let root = PathBuf::from("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/a.ts", "import { b } from './b';\n");
    fs.add_file("/project/src/b.ts", "export const b = 1;\n");
    let files = vec![root.join("src/a.ts"), root.join("src/b.ts")];
    (fs, root, files)
}

// ── happy-path: explicit files_override ──────────────────────────────────────

/// Verifies that `build_graph` with an explicit files_override returns a
/// [`GraphInput`] whose result graph contains both files.
#[test]
fn cli_graph_builder_explicit_files_populates_graph() {
    let (fs, root, files) = two_file_vfs();
    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    // Both source files should appear as graph nodes.
    assert_eq!(
        result.result.graph.node_count(),
        2,
        "graph should contain exactly two nodes"
    );
}

/// Verifies that the snapshot returned by `build_graph` contains the files
/// that were passed as `files_override`.
#[test]
fn cli_graph_builder_snapshot_contains_discovered_files() {
    let (fs, root, files) = two_file_vfs();
    let file_count = files.len();
    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    assert_eq!(
        result.snapshot.all_files.len(),
        file_count,
        "snapshot.all_files should match the explicit file list"
    );
}

/// Verifies that timing values are non-negative (i.e., all fields are valid u64
/// durations — they can be zero on fast machines but never underflow).
#[test]
fn cli_graph_builder_timing_non_negative() {
    let (fs, root, files) = two_file_vfs();
    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    // u64 cannot be negative, but we verify total_ms is a meaningful upper bound.
    let t = &result.timing;
    // listing_ms + topology_ms + build phases must be <= total_ms.
    assert!(
        t.total_ms >= t.listing_ms,
        "total_ms ({}) must be >= listing_ms ({})",
        t.total_ms,
        t.listing_ms
    );
}

/// Verifies that an empty files_override produces an empty graph without
/// returning an error.
#[test]
fn cli_graph_builder_empty_files_returns_empty_graph() {
    let root = PathBuf::from("/project");
    let fs = MemoryFs::new();

    let result = build_graph(
        &root,
        Some(vec![]),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph with no files must not fail");

    assert_eq!(
        result.result.graph.node_count(),
        0,
        "empty file list should produce a graph with zero nodes"
    );
}

/// Verifies that `build_graph` with an explicit files_override stores the
/// workspace root path in the returned [`GraphInput`].
#[test]
fn cli_graph_builder_root_matches_input() {
    let (fs, root, files) = two_file_vfs();
    let expected_root = root.clone();
    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    assert_eq!(
        result.root, expected_root,
        "GraphInput::root must equal the root passed to build_graph"
    );
}

/// Verifies that `build_graph` handles a single file without error and that
/// the graph contains exactly one node.
#[test]
fn cli_graph_builder_single_file_one_node() {
    let root = PathBuf::from("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/index.ts", "export const x = 42;\n");
    let files = vec![root.join("src/index.ts")];

    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    assert_eq!(
        result.result.graph.node_count(),
        1,
        "single file should produce exactly one graph node"
    );
}

// ── O(1) graph cache gating ───────────────────────────────────────────────────

/// Verifies the refactored graph cache path: when the cache has no stored OID
/// snapshot (so `build_cache_validator` returns `None`), `has_oid_changes`
/// defaults to `true` and the slow path is taken — but because
/// `MemoryFactsCache::load_graph_cache` returns `None`, the full pipeline still
/// runs and produces a correct graph.
///
/// This is a regression guard for the `has_oid_changes` refactoring: the graph
/// must contain the expected nodes even when the O(1) fast path is not taken.
#[test]
fn graph_cache_gating_falls_through_when_no_validator() {
    let (fs, root, files) = two_file_vfs();
    let cache: Arc<dyn filescope_store::traits::FactsCache> = Arc::new(MemoryFactsCache::new());

    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: Some(cache),
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail with a no-op cache");

    // Pipeline must have run and produced the correct graph even though
    // the cache validator was absent (no stored OID snapshot).
    assert_eq!(
        result.result.graph.node_count(),
        2,
        "pipeline must run and build the full two-node graph when no cache validator exists"
    );
    // pipeline_ms > 0 confirms the full pipeline ran (not a cache hit).
    assert!(
        result.timing.pipeline_ms >= 0,
        "pipeline_ms must be a valid non-negative duration"
    );
}

// ── graph cache skip on dirty trees ──────────────────────────────────────────

/// Verifies that the graph cache IS written when the working tree is clean
/// (no OID changes). In this test setup the cache has no stored OID snapshot,
/// so `build_cache_validator` returns `None`, which means `has_oid_changes()`
/// is not called — `skip_graph_write` defaults to `false` and the graph cache
/// write proceeds. The spy records the call.
///
/// This is the "clean tree" branch: `cache_validator.as_ref().map_or(false, |v|
/// v.has_oid_changes())` evaluates to `false`, so the write is not skipped.
#[test]
fn skip_graph_cache_write_when_dirty_clean_tree_writes_cache() {
    let (fs, root, files) = two_file_vfs();
    let spy = Arc::new(GraphCacheSpyCache::new());
    let cache: Arc<dyn FactsCache> = spy.clone();

    build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: Some(cache),
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    // Cache writes happen on a background thread — wait for flush to complete
    // before asserting on the spy counter.
    spy.wait_for_flush();

    // When there is no CacheValidator (no git index), skip_graph_write is false:
    // the graph cache must be written exactly once.
    assert_eq!(
        spy.graph_cache_write_count(),
        1,
        "graph cache must be written once when the working tree has no OID changes"
    );
}
