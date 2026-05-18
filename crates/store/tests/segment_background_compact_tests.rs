//! Tests for SEG-010: background compaction triggered by SegmentStore::flush.

/// Helper to flush N single-key segments.
fn flush_n_times(store: &soll_store::segment::store::SegmentStore, count: usize) {
    for i in 0..count {
        let key = [i as u8; 8];
        let payload = vec![i as u8; 64];
        store.put(key, payload);
        store.flush().unwrap();
    }
}

#[test]
fn compact_threshold_constant_exists() {
    // This test verifies that COMPACT_THRESHOLD is accessible and has the expected value
    let threshold = soll_store::segment::store::COMPACT_THRESHOLD;
    assert_eq!(threshold, 16, "COMPACT_THRESHOLD should be 16");
}

/// List segment files in packs/.
fn list_segment_files(packs_dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(packs_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "seg") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[test]
fn flush_below_threshold_does_not_spawn_compactor() {
    use std::thread;
    use std::time::Duration;
    use tempfile::TempDir;

    let tmp = TempDir::new().unwrap();
    let store = soll_store::segment::store::SegmentStore::open(tmp.path()).unwrap();

    // Flush 5 times (well below threshold of 16)
    flush_n_times(&store, 5);

    // Give any potential background compaction time to run
    thread::sleep(Duration::from_millis(100));

    // Should have exactly 5 segments (no compaction happened)
    let packs_dir = tmp.path().join("packs");
    let segments = list_segment_files(&packs_dir);
    assert_eq!(segments.len(), 5, "expected 5 segments, no compaction");
}

#[test]
fn flush_above_threshold_spawns_background_compactor() {
    use tempfile::TempDir;

    let tmp = TempDir::new().unwrap();
    let store = soll_store::segment::store::SegmentStore::open(tmp.path()).unwrap();

    // Flush COMPACT_THRESHOLD + 5 times (21 with threshold=16)
    let flush_count = soll_store::segment::store::COMPACT_THRESHOLD + 5;
    flush_n_times(&store, flush_count);

    // Wait for the background compactor to finish before observing disk state.
    // Drop alone is not enough because the compactor thread holds an Arc clone,
    // so SegmentStore::drop only runs after the thread exits — this method is
    // the explicit "wait for compaction" handshake.
    store.join_compactor();
    drop(store);

    // After join + drop, compaction should have completed
    let packs_dir = tmp.path().join("packs");
    let segments = list_segment_files(&packs_dir);

    // Final segment count should be <= COMPACT_THRESHOLD
    assert!(
        segments.len() <= soll_store::segment::store::COMPACT_THRESHOLD,
        "expected segments.len() <= {}, got {}",
        soll_store::segment::store::COMPACT_THRESHOLD,
        segments.len()
    );

    // Verify all keys are still present by opening a fresh store
    let store2 = soll_store::segment::store::SegmentStore::open(tmp.path()).unwrap();
    for i in 0..flush_count {
        let key = [i as u8; 8];
        let payload = store2.get(&key);
        assert!(
            payload.is_some(),
            "key {} should be present after compaction",
            i
        );
        assert_eq!(payload.unwrap(), vec![i as u8; 64]);
    }
}
