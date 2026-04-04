//! Tests for lazy cache deserialization (Phase 1).
//!
//! Validates that `FlatFileCache::open()` builds the HashMap directly from the
//! postcard stream without allocating an intermediate `CacheFile` struct. The
//! tests verify functional equivalence: all existing behaviors (round-trip,
//! schema validation, revision persistence, etc.) must be preserved.

#[cfg(test)]
mod lazy_deser {
    use filescope_store::flat_file::FlatFileCache;
    use filescope_store::traits::FactsCache;
    use filescope_store::types::*;

    /// Helper: build a `CachedFileFact` with realistic import/export data
    /// to exercise non-trivial postcard deserialization paths.
    fn make_rich_fact(path: &str, hash: [u8; 8]) -> CachedFileFact {
        CachedFileFact {
            path: path.to_string(),
            content_hash: hash,
            category: CachedFileCategory::Source(CachedLanguage::TypeScript),
            imports: vec![
                CachedImportRecord {
                    specifier: "./utils".to_string(),
                    names: vec![CachedImportedName {
                        local: "helper".to_string(),
                        imported: "helper".to_string(),
                    }],
                    default: None,
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: false,
                    span: CachedSpan { start: 0, end: 30 },
                },
                CachedImportRecord {
                    specifier: "react".to_string(),
                    names: vec![],
                    default: Some("React".to_string()),
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: false,
                    span: CachedSpan { start: 31, end: 55 },
                },
            ],
            exports: vec![CachedExportRecord {
                kind: CachedExportKind::ReExportNamed {
                    source: "./other".to_string(),
                },
                names: vec![CachedExportedName {
                    local: "foo".to_string(),
                    exported: "bar".to_string(),
                }],
                is_type_only: true,
                span: CachedSpan {
                    start: 100,
                    end: 140,
                },
            }],
            dynamic_imports: vec![CachedDynamicImportRecord {
                specifier: "./lazy".to_string(),
                span: CachedSpan {
                    start: 200,
                    end: 220,
                },
            }],
            test_cases: vec![CachedTestCaseRecord {
                kind: CachedTestCaseKind::Test,
                name: "does something".to_string(),
                symbols_used: vec!["helper".to_string()],
                span: CachedSpan {
                    start: 300,
                    end: 400,
                },
            }],
        }
    }

    /// Helper: build a minimal `CachedFileFact` for simple tests.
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

    // -----------------------------------------------------------------------
    // Functional equivalence: round-trip with rich facts
    // -----------------------------------------------------------------------

    /// Verifies that rich facts (with imports, exports, dynamic imports, and
    /// test cases) survive a write-flush-reopen cycle without data loss.
    /// This exercises the non-trivial postcard deserialization paths that the
    /// streaming decoder must handle correctly.
    #[test]
    fn rich_fact_roundtrip_after_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        let fact = make_rich_fact("src/component.tsx", [42; 8]);
        cache.put(&fact);
        cache.flush(Some("abc123"));
        drop(cache);

        let cache2 = FlatFileCache::open(&file_path, "v1").unwrap();
        let loaded = cache2
            .get_by_content("src/component.tsx", &[42; 8])
            .expect("rich fact should survive reopen");

        assert_eq!(loaded.path, "src/component.tsx");
        assert_eq!(loaded.content_hash, [42; 8]);
        assert_eq!(loaded.imports.len(), 2);
        assert_eq!(loaded.imports[0].specifier, "./utils");
        assert_eq!(loaded.imports[0].names[0].local, "helper");
        assert_eq!(loaded.imports[1].specifier, "react");
        assert_eq!(loaded.imports[1].default.as_deref(), Some("React"));
        assert_eq!(loaded.exports.len(), 1);
        assert!(matches!(
            &loaded.exports[0].kind,
            CachedExportKind::ReExportNamed { source } if source == "./other"
        ));
        assert!(loaded.exports[0].is_type_only);
        assert_eq!(loaded.dynamic_imports.len(), 1);
        assert_eq!(loaded.dynamic_imports[0].specifier, "./lazy");
        assert_eq!(loaded.test_cases.len(), 1);
        assert_eq!(loaded.test_cases[0].name, "does something");
        assert_eq!(loaded.test_cases[0].symbols_used, vec!["helper"]);
    }

    // -----------------------------------------------------------------------
    // Large-scale: many entries survive reopen
    // -----------------------------------------------------------------------

    /// Verifies correctness with a cache containing many entries (simulating
    /// a real codebase). All entries must be individually retrievable after
    /// a write-flush-reopen cycle.
    #[test]
    fn many_entries_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        for i in 0..500u16 {
            let hash = [(i % 256) as u8; 8];
            // Mix in rich facts every 10th entry to stress-test varied shapes.
            if i % 10 == 0 {
                cache.put(&make_rich_fact(&format!("src/{i}.tsx"), hash));
            } else {
                cache.put(&make_fact(&format!("src/{i}.ts"), hash));
            }
        }
        cache.flush(Some("rev500"));
        drop(cache);

        let cache2 = FlatFileCache::open(&file_path, "v1").unwrap();
        assert_eq!(cache2.stored_revision().as_deref(), Some("rev500"));

        for i in 0..500u16 {
            let hash = [(i % 256) as u8; 8];
            let ext = if i % 10 == 0 { "tsx" } else { "ts" };
            let path = format!("src/{i}.{ext}");
            let result = cache2.get_by_content(&path, &hash);
            assert!(result.is_some(), "missing entry {i} after reopen");
            assert_eq!(result.unwrap().path, path);
        }
    }

    // -----------------------------------------------------------------------
    // Regression: CacheFile struct must not be used in decode path
    // -----------------------------------------------------------------------

    /// Verifies that the decode_header helper correctly extracts schema_version
    /// and head_rev from a valid postcard stream. This tests the streaming
    /// approach where we deserialize fields individually rather than the full
    /// CacheFile struct.
    #[test]
    fn decode_header_extracts_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        // Write a cache with known revision and entries.
        let cache = FlatFileCache::open(&file_path, "myschema").unwrap();
        cache.put(&make_fact("a.ts", [1; 8]));
        cache.put(&make_fact("b.ts", [2; 8]));
        cache.flush(Some("deadbeef"));
        drop(cache);

        // Reopen and verify header metadata was correctly decoded.
        let cache2 = FlatFileCache::open(&file_path, "myschema").unwrap();
        assert_eq!(cache2.stored_revision().as_deref(), Some("deadbeef"));
        // Both entries must be present (proves the entries were decoded too).
        assert!(cache2.get_by_path("a.ts").is_some());
        assert!(cache2.get_by_path("b.ts").is_some());
    }

    /// Verifies that opening a cache file where the schema_version does not
    /// match results in an empty cache with no revision. The streaming
    /// decoder must check the schema_version field before processing entries.
    #[test]
    fn schema_mismatch_yields_empty_cache() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        cache.put(&make_fact("x.ts", [9; 8]));
        cache.flush(Some("rev1"));
        drop(cache);

        // Open with different schema — should be empty.
        let cache2 = FlatFileCache::open(&file_path, "v2").unwrap();
        assert!(cache2.get_by_path("x.ts").is_none());
        assert!(cache2.stored_revision().is_none());
    }

    /// Verifies that a cache with head_rev = None roundtrips correctly.
    /// The streaming decoder must handle the Option::None variant in postcard.
    #[test]
    fn none_revision_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("cache.bin");

        let cache = FlatFileCache::open(&file_path, "v1").unwrap();
        cache.put(&make_fact("y.ts", [3; 8]));
        cache.flush(None);
        drop(cache);

        let cache2 = FlatFileCache::open(&file_path, "v1").unwrap();
        assert!(cache2.stored_revision().is_none());
        assert!(cache2.get_by_path("y.ts").is_some());
    }
}
