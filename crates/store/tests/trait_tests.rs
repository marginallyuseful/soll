mod store_trait {
    use filescope_store::memory::MemoryFactsCache;
    use filescope_store::traits::FactsCache;
    use filescope_store::types::{CachedFileCategory, CachedFileFact};

    /// Helper to build a minimal `CachedFileFact` with a given path and hash.
    fn make_fact(path: &str, hash: [u8; 8]) -> CachedFileFact {
        CachedFileFact {
            path: path.to_string(),
            content_hash: hash,
            category: CachedFileCategory::Unknown,
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            annotations: vec![],
            collector_fingerprint: [0u8; 8],
        }
    }

    #[test]
    fn put_get_by_content_round_trip() {
        let cache = MemoryFactsCache::new();
        let hash = [1, 2, 3, 4, 5, 6, 7, 8];
        let fact = make_fact("src/lib.rs", hash);

        cache.put(&fact);
        let retrieved = cache.get_by_content("src/lib.rs", &hash);

        assert_eq!(retrieved, Some(fact));
    }

    #[test]
    fn get_by_content_hash_mismatch_returns_none() {
        let cache = MemoryFactsCache::new();
        let fact = make_fact("src/lib.rs", [1, 2, 3, 4, 5, 6, 7, 8]);

        cache.put(&fact);
        let wrong_hash = [0, 0, 0, 0, 0, 0, 0, 0];
        let retrieved = cache.get_by_content("src/lib.rs", &wrong_hash);

        assert_eq!(retrieved, None);
    }

    #[test]
    fn get_by_path_returns_regardless_of_hash() {
        let cache = MemoryFactsCache::new();
        let fact = make_fact("src/main.rs", [10, 20, 30, 40, 50, 60, 70, 80]);

        cache.put(&fact);
        let retrieved = cache.get_by_path("src/main.rs");

        assert_eq!(retrieved, Some(fact));
    }

    #[test]
    fn overwrite_replaces_previous_entry() {
        let cache = MemoryFactsCache::new();
        let fact_v1 = make_fact("src/lib.rs", [1, 1, 1, 1, 1, 1, 1, 1]);
        let fact_v2 = make_fact("src/lib.rs", [2, 2, 2, 2, 2, 2, 2, 2]);

        cache.put(&fact_v1);
        cache.put(&fact_v2);

        let retrieved = cache.get_by_path("src/lib.rs");
        assert_eq!(retrieved, Some(fact_v2));

        let old = cache.get_by_content("src/lib.rs", &[1, 1, 1, 1, 1, 1, 1, 1]);
        assert_eq!(old, None);
    }

    #[test]
    fn get_on_empty_cache_returns_none() {
        let cache = MemoryFactsCache::new();

        assert_eq!(cache.get_by_path("nonexistent.rs"), None);
        assert_eq!(cache.get_by_content("nonexistent.rs", &[0; 8]), None);
    }

    #[test]
    fn stored_revision_initially_none() {
        let cache = MemoryFactsCache::new();
        assert_eq!(cache.stored_revision(), None);
    }

    #[test]
    fn stored_revision_after_flush() {
        let cache = MemoryFactsCache::new();

        cache.flush(Some("abc123"));
        assert_eq!(cache.stored_revision(), Some("abc123".to_string()));

        cache.flush(Some("def456"));
        assert_eq!(cache.stored_revision(), Some("def456".to_string()));

        cache.flush(None);
        assert_eq!(cache.stored_revision(), None);
    }
}
