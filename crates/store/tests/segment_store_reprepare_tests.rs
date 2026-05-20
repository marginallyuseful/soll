//! Tests for SegmentStore::reprepare and get_with_retry (SEG-006).

use soll_store::segment::format::Key;
use soll_store::segment::store::SegmentStore;
use soll_store::segment::writer::{segment_filename, write_segment};
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

/// Helper to write a segment externally (simulates another process).
fn externally_write_segment(packs_dir: &Path, entries: &[(Key, Vec<u8>)]) -> std::io::Result<()> {
    // Generate a unique filename for this external write
    let session_id = std::process::id() as u64
        ^ std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
    let seg_path = segment_filename(packs_dir, session_id);
    write_segment(&seg_path, entries)
}

#[test]
fn reprepare_picks_up_externally_written_segment() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // Initially empty
    assert_eq!(store.segment_count(), 0);

    // Write a segment externally
    let key = [42u8; 8];
    let payload = b"external data".to_vec();
    let packs_dir = tmp.path().join("packs");
    externally_write_segment(&packs_dir, &[(key, payload.clone())]).unwrap();

    // Reprepare should pick it up
    let count = store.reprepare().unwrap();
    assert_eq!(count, 1, "reprepare should load 1 new segment");
    assert_eq!(store.segment_count(), 1);

    // Get should now find the key
    let result = store.get(&key);
    assert_eq!(result, Some(payload));
}

#[test]
fn reprepare_after_self_flush_is_noop() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // Put and flush
    let key = [1u8; 8];
    store.put(key, b"data".to_vec());
    store.flush().unwrap();

    assert_eq!(store.segment_count(), 1);

    // Reprepare should return 0 (no new segments loaded) because self_flushed is true
    let count = store.reprepare().unwrap();
    assert_eq!(count, 0, "reprepare after self flush should be no-op");
    assert_eq!(
        store.segment_count(),
        1,
        "segment count should be unchanged"
    );
}

#[test]
fn reprepare_returns_zero_when_no_new_segments_on_disk() {
    let tmp = TempDir::new().unwrap();
    let packs_dir = tmp.path().join("packs");
    std::fs::create_dir_all(&packs_dir).unwrap();

    // Pre-populate with one segment, then open the store so it loads.
    let key = [99u8; 8];
    let payload = b"pre-existing".to_vec();
    externally_write_segment(&packs_dir, &[(key, payload)]).unwrap();

    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());
    assert_eq!(store.segment_count(), 1);

    // Reprepare reads packs/ on every call (the old mtime-equality debounce
    // was unsound on second-granular filesystems). With no new segments on
    // disk vs the in-memory set, it must return 0.
    let count = store.reprepare().unwrap();
    assert_eq!(count, 0, "no new segments → reprepare returns 0");
    assert_eq!(
        store.segment_count(),
        1,
        "segment count should be unchanged"
    );
}

#[test]
fn reprepare_picks_up_after_external_write_when_self_flushed_is_false() {
    let tmp = TempDir::new().unwrap();
    let packs_dir = tmp.path().join("packs");

    // Process 1: write a segment via normal flush
    let store1 = Arc::new(SegmentStore::open(tmp.path()).unwrap());
    store1.put([1u8; 8], b"from_store1".to_vec());
    store1.flush().unwrap();
    drop(store1);

    // Process 2: open a SECOND store (self_flushed = false)
    let store2 = Arc::new(SegmentStore::open(tmp.path()).unwrap());
    assert_eq!(
        store2.segment_count(),
        1,
        "store2 should see store1's segment"
    );

    // Externally write a new segment
    let key = [2u8; 8];
    let payload = b"external".to_vec();
    externally_write_segment(&packs_dir, &[(key, payload.clone())]).unwrap();

    // Reprepare on store2 should pick up the new segment
    let count = store2.reprepare().unwrap();
    assert_eq!(count, 1, "reprepare should load the new external segment");
    assert_eq!(store2.segment_count(), 2);

    // Get should find the new key
    assert_eq!(store2.get(&key), Some(payload));
}

#[test]
fn reprepare_does_not_double_count_known_segments() {
    let tmp = TempDir::new().unwrap();
    let packs_dir = tmp.path().join("packs");
    std::fs::create_dir_all(&packs_dir).unwrap();

    // Pre-populate with one segment
    externally_write_segment(&packs_dir, &[([1u8; 8], b"data1".to_vec())]).unwrap();

    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());
    assert_eq!(store.segment_count(), 1);

    // First reprepare (mtime unchanged, should be no-op)
    let count1 = store.reprepare().unwrap();
    assert_eq!(count1, 0, "first reprepare should be no-op");
    assert_eq!(store.segment_count(), 1);

    // Second reprepare (still no-op)
    let count2 = store.reprepare().unwrap();
    assert_eq!(count2, 0, "second reprepare should still be no-op");
    assert_eq!(store.segment_count(), 1);
}

#[test]
fn reprepare_skips_malformed_segments() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // Write a malformed segment (just junk bytes)
    let packs_dir = tmp.path().join("packs");
    let junk_path = packs_dir.join("junk.seg");
    std::fs::write(&junk_path, b"junk").unwrap();

    // Reprepare should skip it and return 0
    // (The implementation logs a warning but doesn't error)
    let count = store.reprepare().unwrap();
    assert_eq!(count, 0, "reprepare should skip malformed segment");
    assert_eq!(store.segment_count(), 0);
}

#[test]
fn get_with_retry_finds_externally_added_key() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    let key = [55u8; 8];

    // Key doesn't exist yet
    assert!(store.get(&key).is_none());

    // Externally write a segment containing the key
    let payload = b"new data".to_vec();
    let packs_dir = tmp.path().join("packs");
    externally_write_segment(&packs_dir, &[(key, payload.clone())]).unwrap();

    // get_with_retry should find it (first get misses, reprepare loads, second get hits)
    let result = store.get_with_retry(&key).unwrap();
    assert_eq!(result, Some(payload));
}

#[test]
fn get_with_retry_short_circuits_after_self_flush() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // Put and flush
    let key1 = [10u8; 8];
    store.put(key1, b"data1".to_vec());
    store.flush().unwrap();

    // After flush, self_flushed is true, so reprepare short-circuits

    // Write a sentinel segment externally
    let sentinel_key = [99u8; 8];
    let sentinel_payload = b"sentinel".to_vec();
    let packs_dir = tmp.path().join("packs");
    externally_write_segment(&packs_dir, &[(sentinel_key, sentinel_payload)]).unwrap();

    // get_with_retry on a key NOT in the store should return None and NOT pick up the sentinel
    let key2 = [20u8; 8];
    let result = store.get_with_retry(&key2).unwrap();
    assert!(result.is_none(), "should not find key2");

    // Verify the sentinel's key is NOT visible (proves reprepare was skipped)
    assert!(
        store.get(&sentinel_key).is_none(),
        "sentinel key should not be visible because reprepare was short-circuited by self_flushed"
    );

    // Segment count should still be 1 (only the self-flushed segment)
    assert_eq!(store.segment_count(), 1);
}
