//! BlobCache trait implementation for SegmentStore.
//!
//! Adapts the low-level `SegmentStore` API (which works with raw bytes) to the
//! `BlobCache` trait (which works with `CachedFileFact` values). Serialization
//! uses postcard for compact binary encoding.

use crate::segment::store::SegmentStore;
use crate::traits::BlobCache;
use crate::types::CachedFileFact;

impl BlobCache for SegmentStore {
    /// Look up a cached fact by its content hash.
    ///
    /// Retrieves raw bytes from the segment store, then deserializes via postcard.
    /// Returns `None` if the key is not found OR if deserialization fails (e.g.
    /// schema version mismatch, corrupted data). Deserialization failures are
    /// silent — the cache layer treats them as cache misses.
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact> {
        // Use fully-qualified syntax to call the inherent method, not the trait method
        let bytes = SegmentStore::get(self, content_hash)?;
        postcard::from_bytes(&bytes).ok()
    }

    /// Buffer a fact for writing.
    ///
    /// Serializes the fact to postcard bytes and buffers them in the segment
    /// store's pending queue. The entry won't be visible until `flush` is called.
    fn put(&self, fact: &CachedFileFact) {
        match postcard::to_allocvec(fact) {
            Ok(bytes) => SegmentStore::put(self, fact.content_hash, bytes),
            Err(e) => {
                tracing::warn!(
                    ?e,
                    path = %fact.path,
                    "failed to serialize CachedFileFact; skipping put"
                );
            }
        }
    }

    /// Flush all buffered blobs to the store.
    ///
    /// Drains the pending queue into a new immutable segment file. On success,
    /// triggers background compaction via `maybe_compact_async` (already wired
    /// inside `SegmentStore::flush`). Returns any I/O error as a String.
    fn flush(&self) -> Result<(), String> {
        SegmentStore::flush(self).map_err(|e| e.to_string())
    }
}
