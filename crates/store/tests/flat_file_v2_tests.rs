//! Tests for the v2 flat-file cache format with string table and compact entries.
//!
//! Verifies round-trip persistence with interners, backward compatibility with v1
//! files, and the take-once semantics of `take_interner()`.

use filescope_store::flat_file::FlatFileCache;
use filescope_store::traits::FactsCache;
use filescope_store::types::*;
use tempfile::NamedTempFile;

#[test]
fn v2_flush_and_reload_preserves_interner() {
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_path_buf();
    drop(tmp); // release file handle

    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        cache.put(&CachedFileFact {
            path: "src/a.ts".to_string(),
            content_hash: [1u8; 8],
            category: CachedFileCategory::Source(CachedLanguage::TypeScript),
            imports: vec![CachedImportRecord {
                specifier: "./utils".to_string(),
                names: vec![],
                default: None,
                namespace: None,
                is_type_only: false,
                is_side_effect: false,
                span: CachedSpan { start: 0, end: 20 },
            }],
            exports: vec![],
            dynamic_imports: vec![],
            annotations: vec![],
            collector_fingerprint: [0u8; 8],
        });
        cache.flush(Some("abc123"));
    }

    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        let interner = cache.take_interner();
        assert!(
            interner.is_some(),
            "v2 cache should produce a loaded interner"
        );
        let interner = interner.unwrap();
        assert!(interner.lookup("src/a.ts").is_some());
        assert!(interner.lookup("./utils").is_some());
    }
}

#[test]
fn v2_round_trip_preserves_facts() {
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_path_buf();
    drop(tmp);

    let original = CachedFileFact {
        path: "src/b.ts".to_string(),
        content_hash: [2u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScriptReact),
        imports: vec![CachedImportRecord {
            specifier: "./utils".to_string(),
            names: vec![CachedImportedName {
                local: "foo".to_string(),
                imported: "foo".to_string(),
            }],
            default: Some("Bar".to_string()),
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            span: CachedSpan { start: 0, end: 30 },
        }],
        exports: vec![CachedExportRecord {
            kind: CachedExportKind::ReExportWildcard {
                source: "./mod".to_string(),
            },
            names: vec![],
            is_type_only: false,
            span: CachedSpan { start: 40, end: 60 },
        }],
        dynamic_imports: vec![CachedDynamicImportRecord {
            specifier: "./lazy".to_string(),
            span: CachedSpan { start: 70, end: 90 },
        }],
        annotations: vec![CachedAnnotation {
            key: "barrel".to_string(),
            value: vec![1],
        }],
        collector_fingerprint: [3u8; 8],
    };

    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        cache.put(&original);
        cache.flush(Some("def456"));
    }
    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        let loaded = cache.get_by_path("src/b.ts");
        assert!(
            loaded.is_some(),
            "fact should be loadable after v2 round-trip"
        );
        let loaded = loaded.unwrap();
        assert_eq!(loaded.path, original.path);
        assert_eq!(loaded.content_hash, original.content_hash);
        assert_eq!(loaded.imports.len(), 1);
        assert_eq!(loaded.imports[0].specifier, "./utils");
        assert_eq!(loaded.imports[0].default, Some("Bar".to_string()));
        assert_eq!(loaded.exports.len(), 1);
        assert_eq!(loaded.dynamic_imports.len(), 1);
        assert_eq!(loaded.annotations.len(), 1);
        assert_eq!(loaded.annotations[0].key, "barrel");
    }
}

#[test]
fn v1_cache_file_triggers_cold_start() {
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_path_buf();
    drop(tmp);

    // Write a minimal v1 header
    let mut data = Vec::new();
    data.extend_from_slice(CACHE_FILE_MAGIC);
    data.extend_from_slice(&1u32.to_le_bytes()); // v1
    std::fs::write(&path, &data).unwrap();

    let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
    assert!(cache.take_interner().is_none());
    assert!(cache.get_by_path("anything").is_none());
}

#[test]
fn take_interner_returns_none_on_second_call() {
    let tmp = NamedTempFile::new().unwrap();
    let path = tmp.path().to_path_buf();
    drop(tmp);

    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        cache.put(&CachedFileFact {
            path: "x.ts".to_string(),
            content_hash: [0u8; 8],
            category: CachedFileCategory::Source(CachedLanguage::TypeScript),
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            annotations: vec![],
            collector_fingerprint: [0u8; 8],
        });
        cache.flush(None);
    }
    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        assert!(cache.take_interner().is_some());
        assert!(
            cache.take_interner().is_none(),
            "second call should return None"
        );
    }
}
