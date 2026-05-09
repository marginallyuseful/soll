//! Tests for SegmentStore data-plane methods: put, get, flush.

use soll_store::segment::store::SegmentStore;
use tempfile::TempDir;

#[test]
fn put_then_get_hits_pending() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let key = [1u8; 8];
    let payload = b"v1".to_vec();

    store.put(key, payload.clone());

    let retrieved = store.get(&key);
    assert_eq!(retrieved, Some(payload));
}

#[test]
fn get_unknown_key_returns_none() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let key = [99u8; 8];
    let retrieved = store.get(&key);
    assert_eq!(retrieved, None);
}

#[test]
fn flush_empty_is_noop() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    store.flush().unwrap();

    // Verify no .seg files were created
    let packs_dir = tmp.path().join("packs");
    let seg_files: Vec<_> = std::fs::read_dir(&packs_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().map_or(false, |ext| ext == "seg"))
        .collect();

    assert_eq!(
        seg_files.len(),
        0,
        "flush on empty pending should not create a segment file"
    );
}

#[test]
fn flush_emits_one_segment_file() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    store.put([1u8; 8], b"v1".to_vec());
    store.put([2u8; 8], b"v2".to_vec());

    store.flush().unwrap();

    // Verify exactly one .seg file was created
    let packs_dir = tmp.path().join("packs");
    let seg_files: Vec<_> = std::fs::read_dir(&packs_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().map_or(false, |ext| ext == "seg"))
        .collect();

    assert_eq!(
        seg_files.len(),
        1,
        "flush should create exactly one segment file"
    );
}

#[test]
fn get_after_flush_hits_segment() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let key = [42u8; 8];
    let payload = b"flushed-value".to_vec();

    store.put(key, payload.clone());
    store.flush().unwrap();

    // Open a NEW SegmentStore on the same root
    let store2 = SegmentStore::open(tmp.path()).unwrap();
    let retrieved = store2.get(&key);

    assert_eq!(retrieved, Some(payload));
}

#[test]
fn last_write_wins_within_pending() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let key = [7u8; 8];
    store.put(key, b"v1".to_vec());
    store.put(key, b"v2".to_vec());

    let retrieved = store.get(&key);
    assert_eq!(retrieved, Some(b"v2".to_vec()));
}

#[test]
fn last_write_wins_across_flushes() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let key = [8u8; 8];

    store.put(key, b"v1".to_vec());
    store.flush().unwrap();

    store.put(key, b"v2".to_vec());
    store.flush().unwrap();

    let retrieved = store.get(&key);
    assert_eq!(retrieved, Some(b"v2".to_vec()));
}

#[test]
fn flush_increments_segment_count() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    assert_eq!(
        store.segment_count(),
        0,
        "fresh store should have 0 segments"
    );

    store.put([1u8; 8], b"first".to_vec());
    store.flush().unwrap();

    assert_eq!(
        store.segment_count(),
        1,
        "after first flush should have 1 segment"
    );

    store.put([2u8; 8], b"second".to_vec());
    store.flush().unwrap();

    assert_eq!(
        store.segment_count(),
        2,
        "after second flush should have 2 segments"
    );
}
