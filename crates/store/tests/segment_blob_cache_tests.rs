//! Tests for BlobCache trait implementation on SegmentStore.

use soll_store::segment::store::SegmentStore;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
use tempfile::TempDir;

#[test]
fn round_trip_cached_file_fact() {
    // Arrange
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let fact = CachedFileFact {
        path: "src/main.rs".to_string(),
        content_hash: [1, 2, 3, 4, 5, 6, 7, 8],
        category: CachedFileCategory::Source(CachedLanguage::Rust),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0; 8],
    };

    // Act: put + flush via BlobCache trait
    BlobCache::put(&*store, &fact);
    BlobCache::flush(&*store).expect("flush should succeed");

    // Assert: get returns the same fact
    let retrieved = BlobCache::get(&*store, &fact.content_hash);
    assert!(retrieved.is_some(), "should retrieve stored fact");
    assert_eq!(
        retrieved.unwrap(),
        fact,
        "round-trip should preserve all fields"
    );
}

#[test]
fn decode_failure_returns_none() {
    // Arrange
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    // Put garbage bytes directly into the segment store (not via BlobCache trait)
    let key = [9, 8, 7, 6, 5, 4, 3, 2];
    let garbage_bytes = vec![0xFF, 0xFE, 0xFD, 0xFC]; // invalid postcard
    SegmentStore::put(&*store, key, garbage_bytes);
    SegmentStore::flush(&*store).expect("flush should succeed");

    // Act: get via BlobCache trait
    let result = BlobCache::get(&*store, &key);

    // Assert: returns None, does not panic
    assert!(
        result.is_none(),
        "invalid postcard bytes should return None"
    );
}

#[test]
fn flush_creates_segment_file() {
    // Arrange
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let fact = CachedFileFact {
        path: "src/lib.rs".to_string(),
        content_hash: [11, 12, 13, 14, 15, 16, 17, 18],
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0; 8],
    };

    // Act: put + flush
    BlobCache::put(&*store, &fact);

    // Verify no segments before flush
    assert_eq!(store.segment_count(), 0, "should start with 0 segments");

    BlobCache::flush(&*store).expect("flush should succeed");

    // Assert: segment file created
    assert_eq!(
        store.segment_count(),
        1,
        "flush should create exactly 1 segment"
    );

    // Verify the fact is still retrievable
    let retrieved = BlobCache::get(&*store, &fact.content_hash);
    assert!(
        retrieved.is_some(),
        "fact should be retrievable after flush"
    );
}
