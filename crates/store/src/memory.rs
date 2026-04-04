//! In-memory implementation of `FactsCache` for testing and short-lived runs.
//!
//! `MemoryFactsCache` stores all entries in a `HashMap` behind a `RwLock`,
//! making it suitable as a test double or as a lightweight cache for single-run
//! pipelines that do not need persistence across processes.

use std::collections::HashMap;
use std::sync::RwLock;

use crate::traits::FactsCache;
use crate::types::{CachedFileFact, CachedResolution, ResolutionCacheKey};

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
    /// Cached specifier resolution results keyed by composite key.
    resolutions: RwLock<HashMap<ResolutionCacheKey, CachedResolution>>,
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

    fn get_resolution(&self, key: &ResolutionCacheKey) -> Option<CachedResolution> {
        let resolutions = self.resolutions.read().expect("resolutions lock poisoned");
        resolutions.get(key).cloned()
    }

    fn put_resolution(&self, key: &ResolutionCacheKey, resolution: &CachedResolution) {
        let mut resolutions = self.resolutions.write().expect("resolutions lock poisoned");
        resolutions.insert(key.clone(), resolution.clone());
    }
}
