//! Tests for SegmentStore bulk-key operations: iter_all_keys, keys_not_in,
//! delete_keys, and take_tombstones.

use soll_store::segment::format::Key;
use soll_store::segment::store::SegmentStore;
use soll_store::segment::writer::write_segment;
use std::collections::HashSet;
use tempfile::TempDir;

#[test]
fn iter_all_keys_yields_union_across_segments() {
    let tmp = TempDir::new().unwrap();
    let packs_dir = tmp.path().join("packs");
    std::fs::create_dir_all(&packs_dir).unwrap();

    // Write segment 1 with [k1, k2]
    let k1 = [1u8; 8];
    let k2 = [2u8; 8];
    let seg1_path = packs_dir.join("0000000000000000-0000000000000001.seg");
    write_segment(&seg1_path, &[(k1, vec![10, 11]), (k2, vec![20, 21])]).unwrap();

    // Write segment 2 with [k2, k3] (k2 is duplicated across segments)
    let k3 = [3u8; 8];
    let seg2_path = packs_dir.join("0000000000000000-0000000000000002.seg");
    write_segment(&seg2_path, &[(k2, vec![22, 23]), (k3, vec![30, 31])]).unwrap();

    let store = SegmentStore::open(tmp.path()).unwrap();
    let keys = store.iter_all_keys();

    // Should contain exactly {k1, k2, k3} (order-independent)
    let key_set: HashSet<Key> = keys.into_iter().collect();
    assert_eq!(key_set.len(), 3);
    assert!(key_set.contains(&k1));
    assert!(key_set.contains(&k2));
    assert!(key_set.contains(&k3));
}

#[test]
fn iter_all_keys_empty_store_returns_empty_vec() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let keys = store.iter_all_keys();
    assert_eq!(keys.len(), 0);
}

#[test]
fn keys_not_in_returns_difference() {
    let tmp = TempDir::new().unwrap();
    let packs_dir = tmp.path().join("packs");
    std::fs::create_dir_all(&packs_dir).unwrap();

    let k1 = [1u8; 8];
    let k2 = [2u8; 8];
    let k3 = [3u8; 8];
    let seg_path = packs_dir.join("0000000000000000-0000000000000001.seg");
    write_segment(&seg_path, &[(k1, vec![10]), (k2, vec![20]), (k3, vec![30])]).unwrap();

    let store = SegmentStore::open(tmp.path()).unwrap();

    // Keep only k2
    let mut keep = HashSet::new();
    keep.insert(k2);

    let diff = store.keys_not_in(&keep);

    // Should return [k1, k3] (order-independent)
    let diff_set: HashSet<Key> = diff.into_iter().collect();
    assert_eq!(diff_set.len(), 2);
    assert!(diff_set.contains(&k1));
    assert!(diff_set.contains(&k3));
    assert!(!diff_set.contains(&k2));
}

#[test]
fn keys_not_in_with_full_keep_returns_empty() {
    let tmp = TempDir::new().unwrap();
    let packs_dir = tmp.path().join("packs");
    std::fs::create_dir_all(&packs_dir).unwrap();

    let k1 = [1u8; 8];
    let k2 = [2u8; 8];
    let seg_path = packs_dir.join("0000000000000000-0000000000000001.seg");
    write_segment(&seg_path, &[(k1, vec![10]), (k2, vec![20])]).unwrap();

    let store = SegmentStore::open(tmp.path()).unwrap();

    // Keep both keys
    let mut keep = HashSet::new();
    keep.insert(k1);
    keep.insert(k2);

    let diff = store.keys_not_in(&keep);
    assert_eq!(diff.len(), 0);
}

#[test]
fn delete_keys_persists_to_tombstones_file() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let k1 = [1u8; 8];
    let k2 = [2u8; 8];

    let n = store.delete_keys(&[k1, k2]).unwrap();
    assert_eq!(n, 2);

    // Read the tombstones file directly
    let tombstones_path = tmp.path().join("packs/.tombstones");
    let content = std::fs::read_to_string(&tombstones_path).unwrap();

    // Each key should be 16 hex chars + newline (17 bytes)
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), 2);

    // Each line should be exactly 16 hex chars
    for line in lines {
        assert_eq!(line.len(), 16);
        // Verify it's hex
        u64::from_str_radix(line, 16).unwrap();
    }
}

#[test]
fn delete_keys_appends_across_calls() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let k1 = [1u8; 8];
    let k2 = [2u8; 8];

    store.delete_keys(&[k1]).unwrap();
    store.delete_keys(&[k2]).unwrap();

    // Read the tombstones file
    let tombstones_path = tmp.path().join("packs/.tombstones");
    let content = std::fs::read_to_string(&tombstones_path).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), 2);
}

#[test]
fn take_tombstones_returns_recorded_keys_and_clears_file() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let k1 = [1u8; 8];
    let k2 = [2u8; 8];

    store.delete_keys(&[k1, k2]).unwrap();

    let tombstones = store.take_tombstones().unwrap();

    // Should return both keys
    assert_eq!(tombstones.len(), 2);
    assert!(tombstones.contains(&k1));
    assert!(tombstones.contains(&k2));

    // Both .tombstones and .tombstones.processing should be absent
    let tombstones_path = tmp.path().join("packs/.tombstones");
    let processing_path = tmp.path().join("packs/.tombstones.processing");
    assert!(!tombstones_path.exists());
    assert!(!processing_path.exists());
}

#[test]
fn take_tombstones_recovers_processing_file_from_prior_crash() {
    let tmp = TempDir::new().unwrap();
    let packs_dir = tmp.path().join("packs");
    std::fs::create_dir_all(&packs_dir).unwrap();

    let k1 = [1u8; 8];
    let k2 = [2u8; 8];

    // Manually create .tombstones.processing to simulate a crash
    let processing_path = packs_dir.join(".tombstones.processing");
    let content = format!(
        "{:016x}\n{:016x}\n",
        u64::from_le_bytes(k1),
        u64::from_le_bytes(k2)
    );
    std::fs::write(&processing_path, content).unwrap();

    let store = SegmentStore::open(tmp.path()).unwrap();
    let tombstones = store.take_tombstones().unwrap();

    // Should return both keys
    assert_eq!(tombstones.len(), 2);
    assert!(tombstones.contains(&k1));
    assert!(tombstones.contains(&k2));

    // .tombstones.processing should be gone
    assert!(!processing_path.exists());
}

#[test]
fn take_tombstones_idempotent_on_empty() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    let tombstones = store.take_tombstones().unwrap();
    assert_eq!(tombstones.len(), 0);
}

#[test]
fn take_tombstones_skips_malformed_lines() {
    let tmp = TempDir::new().unwrap();
    let packs_dir = tmp.path().join("packs");
    std::fs::create_dir_all(&packs_dir).unwrap();

    let k1 = [1u8; 8];
    let k2 = [2u8; 8];

    // Write tombstones file with one valid line, one garbage line, one valid line
    let tombstones_path = packs_dir.join(".tombstones");
    let content = format!(
        "{:016x}\ngarbage_line_not_hex\n{:016x}\n",
        u64::from_le_bytes(k1),
        u64::from_le_bytes(k2)
    );
    std::fs::write(&tombstones_path, content).unwrap();

    let store = SegmentStore::open(tmp.path()).unwrap();
    let tombstones = store.take_tombstones().unwrap();

    // Should return only the 2 valid keys, skipping the garbage line
    assert_eq!(tombstones.len(), 2);
    assert!(tombstones.contains(&k1));
    assert!(tombstones.contains(&k2));
}
