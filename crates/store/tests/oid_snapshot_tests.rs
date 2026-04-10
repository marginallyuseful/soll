//! Tests for OID snapshot storage in `FlatFileCache`.
//!
//! Verifies that git object-ID snapshots can be stored, flushed to disk, and
//! reloaded across cache instances, enabling cross-run cache invalidation.

#[cfg(test)]
mod oid_snapshot {
    use filescope_store::flat_file::FlatFileCache;
    use filescope_store::traits::FactsCache;

    /// Round-trip: store 2 entries, flush, reopen, load, verify entries match.
    #[test]
    fn oid_snapshot_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let oid_a: [u8; 20] = [0xAA; 20];
        let oid_b: [u8; 20] = [0xBB; 20];

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        cache.store_oid_snapshot(&[("src/a.ts", &oid_a), ("src/b.ts", &oid_b)]);
        cache.flush(None);
        drop(cache);

        let cache2 = FlatFileCache::open(&file_path, "v1").unwrap();
        let snapshot = cache2.load_oid_snapshot().expect("snapshot should exist");

        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot.get("src/a.ts"), Some(&oid_a));
        assert_eq!(snapshot.get("src/b.ts"), Some(&oid_b));
    }

    /// Store 0 entries, flush, reopen, load — result is an empty map.
    #[test]
    fn oid_snapshot_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        cache.store_oid_snapshot(&[]);
        cache.flush(None);
        drop(cache);

        let cache2 = FlatFileCache::open(&file_path, "v1").unwrap();
        let snapshot = cache2
            .load_oid_snapshot()
            .expect("snapshot should exist for empty store");
        assert!(snapshot.is_empty());
    }

    /// No flush → `load_oid_snapshot` returns `None`.
    #[test]
    fn oid_snapshot_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        // No store_oid_snapshot, no flush.
        assert!(cache.load_oid_snapshot().is_none());
    }
}
