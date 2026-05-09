//! Tests for segment compaction.

use std::fs;
use tempfile::TempDir;

use soll_store::segment::compactor::sweep_stale_temps;

#[test]
fn sweep_stale_temps_removes_tmp_files() {
    let tmp = TempDir::new().unwrap();
    let packs = tmp.path().join("packs");
    fs::create_dir_all(&packs).unwrap();

    // Create some .tmp files and a .seg file
    fs::write(packs.join("a.tmp"), b"junk").unwrap();
    fs::write(packs.join("b.tmp"), b"junk").unwrap();
    fs::write(packs.join("c.seg"), b"valid").unwrap();

    let swept = sweep_stale_temps(&packs).unwrap();
    assert_eq!(swept, 2);

    // Only c.seg should remain
    let remaining: Vec<_> = fs::read_dir(&packs)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(remaining, vec!["c.seg"]);
}

#[test]
fn sweep_stale_temps_on_empty_dir() {
    let tmp = TempDir::new().unwrap();
    let packs = tmp.path().join("packs");
    fs::create_dir_all(&packs).unwrap();

    let swept = sweep_stale_temps(&packs).unwrap();
    assert_eq!(swept, 0);
}

use soll_store::segment::compactor::compact_with_lock;
use soll_store::segment::format::Key;
use soll_store::segment::store::SegmentStore;
use std::sync::Arc;

/// Helper to create a key from a u8 value
fn key(n: u8) -> Key {
    [n, 0, 0, 0, 0, 0, 0, 0]
}

/// Helper to create test payload
fn payload(n: u8) -> Vec<u8> {
    vec![n; 64]
}

#[test]
fn compact_with_lock_merges_two_segments_into_one() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // Create two segments via flush
    store.put(key(1), payload(1));
    store.flush().unwrap();
    store.put(key(2), payload(2));
    store.flush().unwrap();

    assert_eq!(store.segment_count(), 2);

    // Compact
    let result = compact_with_lock(&store).unwrap();
    assert!(result.is_some(), "compaction should succeed");

    // Should now have exactly 1 segment
    let packs = tmp.path().join("packs");
    let seg_files: Vec<_> = fs::read_dir(&packs)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .map(|ext| ext == "seg")
                .unwrap_or(false)
        })
        .collect();
    assert_eq!(seg_files.len(), 1);

    // Both keys should be present in the compacted segment
    let store2 = SegmentStore::open(tmp.path()).unwrap();
    assert_eq!(store2.get(&key(1)), Some(payload(1)));
    assert_eq!(store2.get(&key(2)), Some(payload(2)));
}

#[test]
fn compact_with_lock_returns_none_when_fewer_than_two_segments() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // No segments - should return None
    let result = compact_with_lock(&store).unwrap();
    assert!(result.is_none(), "should return None with 0 segments");

    // One segment - should return None
    store.put(key(1), payload(1));
    store.flush().unwrap();
    assert_eq!(store.segment_count(), 1);

    let result = compact_with_lock(&store).unwrap();
    assert!(result.is_none(), "should return None with 1 segment");
}

#[test]
fn compact_with_lock_honors_tombstones() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // First flush: k1, k2
    store.put(key(1), payload(1));
    store.put(key(2), payload(2));
    store.flush().unwrap();

    // Delete k1
    store.delete_keys(&[key(1)]).unwrap();

    // Second flush: k3
    store.put(key(3), payload(3));
    store.flush().unwrap();

    assert_eq!(store.segment_count(), 2);

    // Compact - should drop k1
    let result = compact_with_lock(&store).unwrap();
    assert!(result.is_some());

    // Reopen and verify k1 is gone, k2 and k3 remain
    let store2 = SegmentStore::open(tmp.path()).unwrap();
    assert_eq!(store2.get(&key(1)), None, "k1 should be deleted");
    assert_eq!(store2.get(&key(2)), Some(payload(2)));
    assert_eq!(store2.get(&key(3)), Some(payload(3)));

    // Tombstones file should be consumed
    let tombstones_path = tmp.path().join("packs").join(".tombstones");
    assert!(
        !tombstones_path.exists(),
        "tombstones file should be consumed"
    );
}

#[test]
#[cfg(unix)]
fn compact_with_lock_bails_when_lock_held() {
    use soll_store::segment::lock::try_acquire;

    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // Create two segments
    store.put(key(1), payload(1));
    store.flush().unwrap();
    store.put(key(2), payload(2));
    store.flush().unwrap();

    // Manually acquire the lock
    let lock_path = tmp.path().join("packs").join(".compact.lock");
    let _guard = match try_acquire(&lock_path).unwrap() {
        soll_store::segment::lock::LockOutcome::Acquired(g) => g,
        _ => panic!("should acquire lock"),
    };

    // Compact should bail
    let result = compact_with_lock(&store).unwrap();
    assert!(result.is_none(), "should return None when lock is held");

    // Segment count unchanged
    assert_eq!(store.segment_count(), 2);
}

#[test]
fn compact_with_lock_sweeps_tmp_before_merging() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // Create two valid segments
    store.put(key(1), payload(1));
    store.flush().unwrap();
    store.put(key(2), payload(2));
    store.flush().unwrap();

    // Drop a stale .tmp file
    let packs = tmp.path().join("packs");
    fs::write(packs.join("stale.tmp"), b"junk").unwrap();

    // Compact
    let result = compact_with_lock(&store).unwrap();
    assert!(result.is_some());

    // .tmp should be gone
    assert!(!packs.join("stale.tmp").exists());
}

#[test]
fn compact_with_lock_last_write_wins_on_overlapping_keys() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // First flush: k1=v1
    store.put(key(1), vec![1]);
    store.flush().unwrap();

    // Second flush: k1=v2 (overwrites)
    store.put(key(1), vec![2]);
    store.flush().unwrap();

    // Compact
    compact_with_lock(&store).unwrap();

    // Should get v2
    let store2 = SegmentStore::open(tmp.path()).unwrap();
    assert_eq!(store2.get(&key(1)), Some(vec![2]));
}

#[test]
fn compact_with_lock_replaces_loaded_segment_set() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // Create two segments
    store.put(key(1), payload(1));
    store.flush().unwrap();
    store.put(key(2), payload(2));
    store.flush().unwrap();

    assert_eq!(store.segment_count(), 2);

    // Compact
    compact_with_lock(&store).unwrap();

    // Should now have 1 segment in the loaded set
    assert_eq!(store.segment_count(), 1);

    // And the keys should still be accessible
    assert_eq!(store.get(&key(1)), Some(payload(1)));
    assert_eq!(store.get(&key(2)), Some(payload(2)));
}

#[test]
fn compact_with_lock_unlinks_absorbed_segments() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());

    // Create two segments
    store.put(key(1), payload(1));
    store.flush().unwrap();
    store.put(key(2), payload(2));
    store.flush().unwrap();

    // Compact
    let result = compact_with_lock(&store).unwrap();
    assert!(result.is_some());

    // After compaction, only the new compacted segment should exist on disk
    let packs = tmp.path().join("packs");
    let seg_files: Vec<_> = fs::read_dir(&packs)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .map(|ext| ext == "seg")
                .unwrap_or(false)
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();

    assert_eq!(seg_files.len(), 1, "should have exactly one segment file");
    assert!(
        seg_files[0].contains("-compact.seg"),
        "should be a compact segment"
    );
}
