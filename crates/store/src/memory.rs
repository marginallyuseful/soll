//! In-memory implementation of `FactsCache` for testing and short-lived runs.
//!
//! `MemoryFactsCache` stores all entries in a `HashMap` behind a `RwLock`,
//! making it suitable as a test double or as a lightweight cache for single-run
//! pipelines that do not need persistence across processes.

use std::collections::HashMap;
use std::sync::RwLock;

use std::sync::Mutex;

use crate::traits::FactsCache;
use crate::types::{
    CachedFileFact, ExtensionIndexCacheFile, GraphCacheFile, ResolutionCacheFile, TopologyCacheFile,
};

/// An in-memory facts cache backed by `RwLock<HashMap>`.
///
/// All operations are thread-safe via reader-writer locks. Reads can proceed
/// concurrently; writes take an exclusive lock. This is the recommended backend
/// for tests and for pipelines where on-disk persistence is not needed.
#[derive(Debug, Default)]
pub struct MemoryFactsCache {
    /// Cached file facts keyed by workspace-relative path.
    entries: RwLock<HashMap<String, CachedFileFact>>,
    /// The git revision recorded at the last `flush` call.
    revision: RwLock<Option<String>>,
    /// In-memory extension index cache (not persisted across processes).
    ext_index_cache: Mutex<Option<ExtensionIndexCacheFile>>,
    /// In-memory topology cache (not persisted across processes).
    topology_cache: Mutex<Option<TopologyCacheFile>>,
}

impl MemoryFactsCache {
    /// Create a new empty in-memory cache.
    ///
    /// Both the entry map and the stored revision start empty.
    pub fn new() -> Self {
        Self::default()
    }
}

impl FactsCache for MemoryFactsCache {
    fn get_by_path(&self, path: &str) -> Option<CachedFileFact> {
        let entries = self.entries.read().expect("entries lock poisoned");
        entries.get(path).cloned()
    }

    fn get_by_content(&self, path: &str, hash: &[u8; 8]) -> Option<CachedFileFact> {
        let entries = self.entries.read().expect("entries lock poisoned");
        entries
            .get(path)
            .filter(|fact| &fact.content_hash == hash)
            .cloned()
    }

    fn put(&self, fact: &CachedFileFact) {
        let mut entries = self.entries.write().expect("entries lock poisoned");
        entries.insert(fact.path.clone(), fact.clone());
    }

    fn flush(&self, head_rev: Option<&str>) {
        let mut revision = self.revision.write().expect("revision lock poisoned");
        *revision = head_rev.map(String::from);
    }

    fn stored_revision(&self) -> Option<String> {
        let revision = self.revision.read().expect("revision lock poisoned");
        revision.clone()
    }

    /// No-op: `MemoryFactsCache` does not persist OID snapshots across runs.
    ///
    /// Call this method to satisfy the trait contract when using an in-memory
    /// cache as a test double; it silently discards the provided entries.
    fn store_oid_snapshot(&self, _entries: &[(&str, &[u8; 20])]) {}

    /// Always returns `None`: `MemoryFactsCache` has no persistent snapshot.
    ///
    /// Because this backend holds no on-disk state, there is no snapshot file
    /// to load between runs.
    fn load_oid_snapshot(&self) -> Option<std::collections::HashMap<String, [u8; 20]>> {
        None
    }

    /// Always returns `None`: `MemoryFactsCache` does not persist the resolution cache.
    ///
    /// Call this method to satisfy the trait contract when using an in-memory
    /// cache as a test double; no data is retained between runs.
    fn load_resolution_cache(&self) -> Option<ResolutionCacheFile> {
        None
    }

    /// No-op: `MemoryFactsCache` does not persist the resolution cache across runs.
    ///
    /// Silently discards the provided cache so callers can use this backend
    /// as a drop-in test double without needing to special-case persistence.
    fn store_resolution_cache(&self, _cache: &ResolutionCacheFile) {}

    /// Always returns `None`: `MemoryFactsCache` does not persist the graph cache.
    ///
    /// Call this method to satisfy the trait contract when using an in-memory
    /// cache as a test double; no data is retained between runs.
    fn load_graph_cache(&self) -> Option<GraphCacheFile> {
        None
    }

    /// No-op: `MemoryFactsCache` does not persist the graph cache across runs.
    ///
    /// Silently discards the provided cache so callers can use this backend
    /// as a drop-in test double without needing to special-case persistence.
    fn store_graph_cache(&self, _cache: &GraphCacheFile) {}

    /// Return the stored extension index cache if one has been stored in this session.
    ///
    /// Because `MemoryFactsCache` holds no on-disk state, this returns `Some`
    /// only when `store_extension_index_cache` was called earlier in the same
    /// process. Useful for round-trip tests without filesystem access.
    fn load_extension_index_cache(&self) -> Option<ExtensionIndexCacheFile> {
        let guard = self
            .ext_index_cache
            .lock()
            .expect("ext_index_cache lock poisoned");
        guard.clone()
    }

    /// Buffer the extension index cache in memory.
    ///
    /// Replaces any previously stored value. Unlike `FlatFileCache`, this
    /// backend holds the data in memory only — it is not flushed to disk.
    fn store_extension_index_cache(&self, cache: &ExtensionIndexCacheFile) {
        let mut guard = self
            .ext_index_cache
            .lock()
            .expect("ext_index_cache lock poisoned");
        *guard = Some(cache.clone());
    }

    /// Return the stored topology cache if one has been stored in this session.
    ///
    /// Because `MemoryFactsCache` holds no on-disk state, this returns `Some`
    /// only when `store_topology_cache` was called earlier in the same
    /// process. Useful for round-trip tests without filesystem access.
    fn load_topology_cache(&self) -> Option<TopologyCacheFile> {
        let guard = self
            .topology_cache
            .lock()
            .expect("topology_cache lock poisoned");
        guard.clone()
    }

    /// Buffer the topology cache in memory.
    ///
    /// Replaces any previously stored value. Unlike `FlatFileCache`, this
    /// backend holds the data in memory only — it is not flushed to disk.
    fn store_topology_cache(&self, cache: &TopologyCacheFile) {
        let mut guard = self
            .topology_cache
            .lock()
            .expect("topology_cache lock poisoned");
        *guard = Some(cache.clone());
    }

    /// Always returns `None`: `MemoryFactsCache` has no persisted string table.
    ///
    /// The in-memory backend never writes a v2 cache file, so there is no
    /// interner to recover on open.
    fn take_interner(&self) -> Option<filescope_core::interner::Interner> {
        None
    }
}
