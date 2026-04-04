//! Integration tests for `SqliteFactsCache`.

#[cfg(test)]
mod store_sqlite {
    use filescope_store::sqlite::SqliteFactsCache;
    use filescope_store::traits::FactsCache;
    use filescope_store::types::*;

    /// Build a minimal `CachedFileFact` for testing.
    fn make_fact(path: &str, hash: [u8; 8]) -> CachedFileFact {
        CachedFileFact {
            path: path.to_string(),
            content_hash: hash,
            category: CachedFileCategory::Source(CachedLanguage::TypeScript),
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            test_cases: vec![],
        }
    }

    #[test]
    fn open_creates_db_and_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("cache.db");

        // Put + flush
        {
            let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
            let fact = make_fact("src/main.ts", [1, 2, 3, 4, 5, 6, 7, 8]);
            cache.put(&fact);
            cache.flush(Some("abc123"));
        }

        // Reopen and verify
        {
            let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
            let loaded = cache.get_by_path("src/main.ts");
            assert!(loaded.is_some());
            let loaded = loaded.unwrap();
            assert_eq!(loaded.path, "src/main.ts");
            assert_eq!(loaded.content_hash, [1, 2, 3, 4, 5, 6, 7, 8]);
        }
    }

    #[test]
    fn get_by_content_hash_mismatch_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("cache.db");

        let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
        let fact = make_fact("src/lib.ts", [1, 0, 0, 0, 0, 0, 0, 0]);
        cache.put(&fact);
        cache.flush(None);

        let wrong_hash = [2, 0, 0, 0, 0, 0, 0, 0];
        assert!(cache.get_by_content("src/lib.ts", &wrong_hash).is_none());
    }

    #[test]
    fn get_by_path_returns_regardless_of_hash() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("cache.db");

        let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
        let fact = make_fact("src/index.ts", [10, 20, 30, 40, 50, 60, 70, 80]);
        cache.put(&fact);
        cache.flush(None);

        let result = cache.get_by_path("src/index.ts");
        assert!(result.is_some());
        assert_eq!(
            result.unwrap().content_hash,
            [10, 20, 30, 40, 50, 60, 70, 80]
        );
    }

    #[test]
    fn schema_version_mismatch_clears_cache() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("cache.db");

        // Write with version "1"
        {
            let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
            cache.put(&make_fact("src/a.ts", [1; 8]));
            cache.flush(Some("rev1"));
        }

        // Reopen with version "2" — cache should be cleared
        {
            let cache = SqliteFactsCache::open(&db_path, "2").unwrap();
            assert!(cache.get_by_path("src/a.ts").is_none());
            // Revision metadata is cleared because the facts were wiped,
            // but head_rev in cache_meta is independent of facts_cache rows.
            // It persists unless explicitly cleared by flush(None).
        }
    }

    #[test]
    fn stored_revision_persists_across_cycles() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("cache.db");

        {
            let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
            assert_eq!(cache.stored_revision(), None);
            cache.flush(Some("deadbeef"));
            assert_eq!(cache.stored_revision(), Some("deadbeef".to_string()));
        }

        // Reopen — revision should be preloaded
        {
            let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
            assert_eq!(cache.stored_revision(), Some("deadbeef".to_string()));
        }

        // Flush with None clears revision
        {
            let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
            cache.flush(None);
            assert_eq!(cache.stored_revision(), None);
        }

        // Reopen confirms None persisted
        {
            let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
            assert_eq!(cache.stored_revision(), None);
        }
    }

    #[test]
    fn flush_makes_entries_visible_to_subsequent_get() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("cache.db");

        let cache = SqliteFactsCache::open(&db_path, "1").unwrap();
        let fact = make_fact("src/new.ts", [9; 8]);

        // Before flush, put entries are not visible via get
        cache.put(&fact);
        assert!(cache.get_by_path("src/new.ts").is_none());

        // After flush, they are
        cache.flush(None);
        let result = cache.get_by_path("src/new.ts");
        assert!(result.is_some());
        assert_eq!(result.unwrap().path, "src/new.ts");
    }
}
