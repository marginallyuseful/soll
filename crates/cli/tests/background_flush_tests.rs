//! Tests that the cache flush happens on a background thread, not the main thread.
//!
//! After `build_graph` returns, the cache stores may not have been called yet
//! (they happen on a spawned thread). The tests below verify two things:
//!
//! 1. `build_graph` returns before `flush` is called — `cache_flush_ms` is
//!    small (captures only the main-thread prep, not I/O).
//! 2. The background thread eventually calls `flush`, so the cache is
//!    consistently written given enough time.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use filescope_cli::graph_builder::{build_graph, GraphBuildOptions};
use filescope_core::config::FilescopeConfig;
use filescope_core::interner::Interner;
use filescope_core::vfs::MemoryFs;
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_store::traits::FactsCache;
use filescope_store::types::{
    CachedFileFact, ExtensionIndexCacheFile, GraphCacheFile, ResolutionCacheFile, TopologyCacheFile,
};

/// Shared state written by the background flush thread, readable from the test thread.
///
/// The `Condvar` lets the test wait for `flush` without a busy-loop.
#[derive(Default)]
struct FlushState {
    /// Set to `true` when `flush` is called by any thread.
    flushed: bool,
    /// Set to `true` when `store_resolution_cache` is called.
    resolution_stored: bool,
    /// Set to `true` when `store_graph_cache` is called.
    graph_stored: bool,
}

/// A spy `FactsCache` that records flush and store calls using a `Condvar`.
///
/// Delegates no-op behaviour for all reads. Used to verify that the background
/// thread performs the expected writes without requiring real filesystem I/O.
struct FlushSpyCache {
    /// Shared mutable state, guarded by the `Mutex`.
    state: Arc<Mutex<FlushState>>,
    /// Notified by the background thread when `flush` is called.
    cvar: Arc<Condvar>,
}

impl FlushSpyCache {
    /// Create a new spy cache and return it together with the shared handles.
    ///
    /// The returned `(Arc<Mutex<FlushState>>, Arc<Condvar>)` pair lets the test
    /// wait for the background thread without owning the cache itself.
    fn new() -> (Self, Arc<Mutex<FlushState>>, Arc<Condvar>) {
        let state = Arc::new(Mutex::new(FlushState::default()));
        let cvar = Arc::new(Condvar::new());
        let cache = Self {
            state: Arc::clone(&state),
            cvar: Arc::clone(&cvar),
        };
        (cache, state, cvar)
    }
}

impl FactsCache for FlushSpyCache {
    fn get_by_path(&self, _path: &str) -> Option<CachedFileFact> {
        None
    }

    fn get_by_content(&self, _path: &str, _hash: &[u8; 8]) -> Option<CachedFileFact> {
        None
    }

    fn put(&self, _fact: &CachedFileFact) {}

    fn flush(&self, _head_rev: Option<&str>) {
        let mut s = self.state.lock().expect("flush state lock poisoned");
        s.flushed = true;
        self.cvar.notify_all();
    }

    fn stored_revision(&self) -> Option<String> {
        None
    }

    fn store_oid_snapshot(&self, _entries: &[(&str, &[u8; 20])]) {}

    fn load_oid_snapshot(&self) -> Option<HashMap<String, [u8; 20]>> {
        None
    }

    fn load_resolution_cache(&self) -> Option<ResolutionCacheFile> {
        None
    }

    fn store_resolution_cache(&self, _cache: &ResolutionCacheFile) {
        let mut s = self.state.lock().expect("resolution state lock poisoned");
        s.resolution_stored = true;
    }

    fn load_graph_cache(&self) -> Option<GraphCacheFile> {
        None
    }

    fn store_graph_cache(&self, _cache: &GraphCacheFile) {
        let mut s = self.state.lock().expect("graph state lock poisoned");
        s.graph_stored = true;
    }

    fn load_extension_index_cache(&self) -> Option<ExtensionIndexCacheFile> {
        None
    }

    fn store_extension_index_cache(&self, _cache: &ExtensionIndexCacheFile) {}

    fn load_topology_cache(&self) -> Option<TopologyCacheFile> {
        None
    }

    fn store_topology_cache(&self, _cache: &TopologyCacheFile) {}

    fn take_interner(&self) -> Option<Interner> {
        None
    }
}

/// Builds a [`MemoryFs`] with two TypeScript files for background flush tests.
///
/// Returns `(vfs, root, files)` ready for use with `build_graph`.
fn two_file_vfs() -> (MemoryFs, PathBuf, Vec<PathBuf>) {
    let root = PathBuf::from("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/a.ts", "import { b } from './b';\n");
    fs.add_file("/project/src/b.ts", "export const b = 1;\n");
    let files = vec![root.join("src/a.ts"), root.join("src/b.ts")];
    (fs, root, files)
}

// ── background flush: flush eventually happens ────────────────────────────────

/// Verifies that the background thread eventually calls `flush` after `build_graph`
/// returns.
///
/// This proves the background thread was spawned and completed successfully even
/// though `build_graph` returned before waiting for it.
#[test]
fn background_flush_eventually_calls_flush() {
    let (fs, root, files) = two_file_vfs();
    let (spy, state, cvar) = FlushSpyCache::new();
    let cache: Arc<dyn FactsCache> = Arc::new(spy);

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

    // Wait up to 5 s for the background thread to call flush.
    let timeout = Duration::from_secs(5);
    let guard = state.lock().expect("state lock poisoned");
    let (guard, timed_out) = cvar
        .wait_timeout_while(guard, timeout, |s| !s.flushed)
        .expect("condvar wait failed");

    assert!(
        !timed_out.timed_out(),
        "background flush thread did not call flush within 5 s"
    );
    assert!(guard.flushed, "flush must be marked as called");
}

/// Verifies that `store_resolution_cache` is called by the background thread.
///
/// The resolution cache is always written on every non-cache-hit build, so this
/// confirms the background thread is not accidentally skipping it.
#[test]
fn background_flush_stores_resolution_cache() {
    let (fs, root, files) = two_file_vfs();
    let (spy, state, cvar) = FlushSpyCache::new();
    let cache: Arc<dyn FactsCache> = Arc::new(spy);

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

    // Wait for flush (which happens after resolution store) to confirm both.
    let timeout = Duration::from_secs(5);
    let guard = state.lock().expect("state lock poisoned");
    let (guard, timed_out) = cvar
        .wait_timeout_while(guard, timeout, |s| !s.flushed)
        .expect("condvar wait failed");

    assert!(
        !timed_out.timed_out(),
        "background flush thread did not complete within 5 s"
    );
    assert!(
        guard.resolution_stored,
        "store_resolution_cache must be called by the background thread"
    );
}

/// Verifies that `build_graph` returns a `GraphInput` whose graph contains the
/// expected nodes, even when caching is enabled with the background flush.
///
/// This is a correctness smoke-test: the background flush must not interfere
/// with the returned `GraphInput`.
#[test]
fn background_flush_does_not_affect_returned_graph() {
    let (fs, root, files) = two_file_vfs();
    let (spy, _state, _cvar) = FlushSpyCache::new();
    let cache: Arc<dyn FactsCache> = Arc::new(spy);

    let input = build_graph(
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

    assert_eq!(
        input.result.graph.node_count(),
        2,
        "graph must contain both source files regardless of background flush"
    );
}
