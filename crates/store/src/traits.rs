//! Trait definitions for the cache abstraction.
//!
//! The `BlobCache` trait is the content-addressed layer used by the git-aware
//! cache. Blobs are keyed by their 8-byte content hash rather than by path.

use crate::types::CachedFileFact;

/// Content-addressed blob cache for the git-aware cache layer.
///
/// Stores `CachedFileFact` entries keyed by their 8-byte content hash. The path
/// field in stored blobs is meaningless — callers must supply the actual path
/// when consuming a retrieved blob.
///
/// Designed for concurrent read access from rayon worker threads. Writes are
/// buffered and flushed in a single transaction.
pub trait BlobCache: Send + Sync {
    /// Look up a cached fact by its content hash.
    ///
    /// Returns `Some(fact)` if a blob with the given hash exists in the store,
    /// or `None` if no matching entry is found.
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact>;

    /// Buffer a fact for writing. Keyed by `fact.content_hash` internally.
    ///
    /// The entry is held in memory until `flush` is called. Duplicate puts
    /// with the same content hash are harmless — the last write wins.
    fn put(&self, fact: &CachedFileFact);

    /// Flush all buffered blobs to the store in a single transaction.
    ///
    /// Returns `Ok(())` on success. Returns `Err(String)` with a human-readable
    /// description if the underlying store write fails.
    fn flush(&self) -> Result<(), String>;
}
