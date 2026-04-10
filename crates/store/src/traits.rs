//! Trait definitions for the facts cache abstraction.
//!
//! The `FactsCache` trait decouples cache consumers (the pipeline) from cache
//! backends (in-memory, on-disk, networked). It exposes a two-tier lookup
//! strategy so callers can choose between fast path-only lookups (tier 1) and
//! content-addressed lookups (tier 2) depending on the trust model.

use crate::types::{
    CachedFileFact, ExtensionIndexCacheFile, GraphCacheFile, ResolutionCacheFile, TopologyCacheFile,
};
use filescope_core::interner::Interner;

/// A thread-safe cache for parsed file facts.
///
/// Implementations store `CachedFileFact` entries keyed by workspace-relative
/// path. The trait provides two lookup tiers:
///
/// - **Tier 1 (`get_by_path`)**: returns the cached entry for a path without
///   verifying its content hash. This is useful when the caller already knows
///   the file has not changed (e.g. same git revision).
/// - **Tier 2 (`get_by_content`)**: returns the cached entry only if the stored
///   content hash matches the provided hash, ensuring content-addressed
///   freshness.
///
/// Writes are buffered until `flush` is called, at which point the backend
/// persists them and records the current git revision.
pub trait FactsCache: Send + Sync {
    /// Tier 1: load by path alone (git-revision validated, no hash check).
    ///
    /// Returns the cached fact for `path` if one exists, regardless of whether
    /// the content hash matches. The caller is responsible for ensuring that
    /// the stored revision is still valid before trusting the result.
    fn get_by_path(&self, path: &str) -> Option<CachedFileFact>;

    /// Tier 2: load by path + content hash (content-addressed).
    ///
    /// Returns the cached fact for `path` only if the stored `content_hash`
    /// matches `hash` byte-for-byte. This is the safe default when the git
    /// revision has changed or is unknown.
    fn get_by_content(&self, path: &str, hash: &[u8; 8]) -> Option<CachedFileFact>;

    /// Store a fact entry (buffered until flush).
    ///
    /// The entry is keyed by `fact.path`. If an entry for the same path
    /// already exists it is overwritten.
    fn put(&self, fact: &CachedFileFact);

    /// Persist buffered writes and update stored git revision.
    ///
    /// `head_rev` is the current HEAD revision string (e.g. a git SHA). Pass
    /// `None` to clear the stored revision (e.g. when the working tree is
    /// dirty).
    fn flush(&self, head_rev: Option<&str>);

    /// Return the stored git revision from the last flush.
    ///
    /// Returns `None` if no flush has occurred or if the last flush was called
    /// with `None`.
    fn stored_revision(&self) -> Option<String>;

    /// Store an index OID snapshot for cross-run cache invalidation.
    ///
    /// Each entry is a `(path, oid)` pair where `path` is a workspace-relative
    /// file path and `oid` is the 20-byte git object ID recorded at index time.
    /// The snapshot is buffered and written to disk on the next `flush` call.
    fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]);

    /// Load the OID snapshot from the last flush.
    ///
    /// Returns `None` if no OID snapshot file exists (i.e. `flush` has not
    /// been called since `store_oid_snapshot` was last invoked, or the backend
    /// does not support persistence).
    fn load_oid_snapshot(&self) -> Option<std::collections::HashMap<String, [u8; 20]>>;

    /// Load the resolution cache from disk.
    ///
    /// Returns `None` if no resolution cache file exists. The caller is
    /// responsible for checking the invalidation key against the current
    /// resolver configuration before trusting the returned entries.
    fn load_resolution_cache(&self) -> Option<ResolutionCacheFile>;

    /// Store the resolution cache (buffered, persisted on flush).
    ///
    /// The cache is buffered in memory and written atomically to
    /// `.filescope/cache.resolutions` on the next `flush` call. Calling this
    /// method multiple times before `flush` replaces the previous value.
    fn store_resolution_cache(&self, cache: &ResolutionCacheFile);

    /// Load the graph cache from disk.
    ///
    /// Returns `None` if no graph cache file exists. The caller is
    /// responsible for checking the invalidation key against the current
    /// graph configuration before trusting the returned data.
    fn load_graph_cache(&self) -> Option<GraphCacheFile>;

    /// Store the graph cache (buffered, persisted on flush).
    ///
    /// The cache is buffered in memory and written atomically to
    /// `.filescope/cache.graph` on the next `flush` call. Calling this
    /// method multiple times before `flush` replaces the previous value.
    fn store_graph_cache(&self, cache: &GraphCacheFile);

    /// Load the extension index cache from disk.
    ///
    /// Returns `None` if no extension index cache file exists. The caller is
    /// responsible for checking the `invalidation_key` against the current
    /// file set hash before trusting the returned entries.
    fn load_extension_index_cache(&self) -> Option<ExtensionIndexCacheFile>;

    /// Store the extension index cache (buffered, persisted on flush).
    ///
    /// The cache is buffered in memory and written atomically to
    /// `.filescope/cache.ext-index` on the next `flush` call. Calling this
    /// method multiple times before `flush` replaces the previous value.
    fn store_extension_index_cache(&self, cache: &ExtensionIndexCacheFile);

    /// Load the workspace topology cache from disk.
    ///
    /// Returns `None` if no topology cache file exists. The caller is
    /// responsible for checking the `invalidation_key` against the current
    /// file set + package.json content hashes before trusting the returned topology.
    fn load_topology_cache(&self) -> Option<TopologyCacheFile>;

    /// Store the workspace topology cache (buffered, persisted on flush).
    ///
    /// The cache is buffered in memory and written atomically to
    /// `.filescope/cache.topology` on the next `flush` call. Calling this
    /// method multiple times before `flush` replaces the previous value.
    fn store_topology_cache(&self, cache: &TopologyCacheFile);

    /// Take the interner loaded from the cache's persisted string table.
    ///
    /// Returns `Some(Interner)` on the first call after `open()` if the cache
    /// file contained a v2 string table. Returns `None` on subsequent calls
    /// or when the cache was empty / v1 format.
    fn take_interner(&self) -> Option<Interner>;
}
