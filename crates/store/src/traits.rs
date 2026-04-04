//! Trait definitions for the facts cache abstraction.
//!
//! The `FactsCache` trait decouples cache consumers (the pipeline) from cache
//! backends (in-memory, on-disk, networked). It exposes a two-tier lookup
//! strategy so callers can choose between fast path-only lookups (tier 1) and
//! content-addressed lookups (tier 2) depending on the trust model.

use crate::types::{CachedFileFact, CachedResolution, ResolutionCacheKey};

/// A thread-safe cache for parsed file facts and specifier resolution results.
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
/// Additionally, `get_resolution` / `put_resolution` provide cross-run caching
/// of specifier resolution results, keyed by `ResolutionCacheKey`.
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

    /// Look up a cached specifier resolution result.
    ///
    /// Returns the previously stored `CachedResolution` for the given composite
    /// key, or `None` if no entry exists. The key includes reducer name,
    /// specifier, from_dir, and optional context fingerprint.
    fn get_resolution(&self, key: &ResolutionCacheKey) -> Option<CachedResolution>;

    /// Store a specifier resolution result (buffered until flush for on-disk backends).
    ///
    /// The entry is keyed by the full `ResolutionCacheKey`. If an entry for the
    /// same key already exists it is overwritten.
    fn put_resolution(&self, key: &ResolutionCacheKey, resolution: &CachedResolution);
}
