//! Tests for the flat-file facts cache.
//!
//! Covers round-trip persistence, hash mismatch, path-only lookup, schema
//! version migration, revision persistence, flush visibility, concurrent
//! reads, overwrites, corrupted files, and multi-entry reopen.

#[cfg(test)]
mod flat_file_cache {
    use filescope_store::flat_file::FlatFileCache;
    use filescope_store::traits::FactsCache;
    use filescope_store::types::*;
    use std::sync::Arc;

    /// Helper: build a minimal CachedFileFact for testing.
    fn make_fact(path: &str, hash: [u8; 8]) -> CachedFileFact {
        CachedFileFact {
            path: path.to_string(),
            content_hash: hash,
            category: CachedFileCategory::Source(CachedLanguage::TypeScript),
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            annotations: vec![],
            collector_fingerprint: [0u8; 8],
        }
    }

    #[test]
    fn open_creates_file_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        let fact = make_fact("src/a.ts", [1; 8]);
        cache.put(&fact);
        cache.flush(Some("abc123"));
        drop(cache);

        assert!(file_path.exists());

        let cache2 = FlatFileCache::open(&file_path, "v1").unwrap();
        let loaded = cache2.get_by_content("src/a.ts", &[1; 8]);
        assert!(loaded.is_some());
        assert_eq!(loaded.unwrap().path, "src/a.ts");
    }

    #[test]
    fn get_by_content_hash_mismatch_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        let fact = make_fact("src/b.ts", [1; 8]);
        cache.put(&fact);
        cache.flush(None);

        let wrong_hash = cache.get_by_content("src/b.ts", &[99; 8]);
        assert!(wrong_hash.is_none());
    }

    #[test]
    fn get_by_path_returns_regardless_of_hash() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        let fact = make_fact("src/c.ts", [5; 8]);
        cache.put(&fact);
        cache.flush(None);

        let result = cache.get_by_path("src/c.ts");
        assert!(result.is_some());
        assert_eq!(result.unwrap().path, "src/c.ts");
    }

    #[test]
    fn schema_version_mismatch_clears_cache() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        cache.put(&make_fact("src/d.ts", [1; 8]));
        cache.flush(Some("rev1"));
        drop(cache);

        // Reopen with different schema version — cache should be cleared.
        let cache2 = FlatFileCache::open(&file_path, "v2").unwrap();
        assert!(cache2.get_by_path("src/d.ts").is_none());
        assert!(cache2.stored_revision().is_none());
    }

    #[test]
    fn stored_revision_persists_across_cycles() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        assert!(cache.stored_revision().is_none());
        cache.flush(Some("deadbeef"));
        drop(cache);

        let cache2 = FlatFileCache::open(&file_path, "v1").unwrap();
        assert_eq!(cache2.stored_revision().as_deref(), Some("deadbeef"));

        cache2.flush(Some("cafebabe"));
        drop(cache2);

        let cache3 = FlatFileCache::open(&file_path, "v1").unwrap();
        assert_eq!(cache3.stored_revision().as_deref(), Some("cafebabe"));
    }

    #[test]
    fn flush_makes_entries_visible() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        cache.put(&make_fact("src/e.ts", [7; 8]));
        cache.flush(None);

        let result = cache.get_by_content("src/e.ts", &[7; 8]);
        assert!(result.is_some());
    }

    #[test]
    fn concurrent_reads_from_arc() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        for i in 0..100u8 {
            cache.put(&make_fact(&format!("src/{i}.ts"), [i; 8]));
        }
        cache.flush(None);

        let cache = Arc::new(cache);

        let handles: Vec<_> = (0..4)
            .map(|t| {
                let c = Arc::clone(&cache);
                std::thread::spawn(move || {
                    for i in 0..100u8 {
                        if i % 4 == t {
                            let result = c.get_by_path(&format!("src/{i}.ts"));
                            assert!(result.is_some(), "missing src/{i}.ts on thread {t}");
                        }
                    }
                })
            })
            .collect();

        for h in handles {
            h.join().unwrap();
        }
    }

    #[test]
    fn put_overwrites_previous_entry() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        cache.put(&make_fact("src/f.ts", [1; 8]));
        cache.flush(None);

        cache.put(&make_fact("src/f.ts", [2; 8]));
        cache.flush(None);

        let result = cache.get_by_content("src/f.ts", &[2; 8]);
        assert!(result.is_some());
        let old = cache.get_by_content("src/f.ts", &[1; 8]);
        assert!(old.is_none());
    }

    #[test]
    fn nonexistent_file_creates_empty_cache() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("new.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        assert!(cache.get_by_path("anything").is_none());
        assert!(cache.stored_revision().is_none());
    }

    #[test]
    fn corrupted_file_treated_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        // Write garbage to the file.
        std::fs::write(&file_path, b"this is not a valid cache file").unwrap();

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        assert!(cache.get_by_path("anything").is_none());
        assert!(cache.stored_revision().is_none());
    }

    #[test]
    fn multiple_entries_survive_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        for i in 0..50u8 {
            cache.put(&make_fact(&format!("src/{i}.ts"), [i; 8]));
        }
        cache.flush(Some("rev50"));
        drop(cache);

        let cache2 = FlatFileCache::open(&file_path, "v1").unwrap();
        for i in 0..50u8 {
            let result = cache2.get_by_content(&format!("src/{i}.ts"), &[i; 8]);
            assert!(result.is_some(), "missing entry {i} after reopen");
        }
        assert_eq!(cache2.stored_revision().as_deref(), Some("rev50"));
    }
}
