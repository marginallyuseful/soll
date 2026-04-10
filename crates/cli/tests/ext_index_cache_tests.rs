//! Tests for ExtensionIndexCacheFile persistence through MemoryFactsCache and FlatFileCache.
//!
//! These tests verify the store layer in isolation. The actual graph builder
//! wiring is covered by the existing cache_cli_tests integration tests.

use filescope_store::memory::MemoryFactsCache;
use filescope_store::traits::FactsCache;
use filescope_store::types::ExtensionIndexCacheFile;

#[test]
fn ext_index_cache_round_trip_memory() {
    let cache = MemoryFactsCache::new();
    let data = ExtensionIndexCacheFile {
        invalidation_key: [42u8; 8],
        entries: vec![
            ("src/utils".to_string(), "src/utils.ts".to_string()),
            ("src/index".to_string(), "src/index.tsx".to_string()),
        ],
    };
    cache.store_extension_index_cache(&data);
    let loaded = cache.load_extension_index_cache().unwrap();
    assert_eq!(loaded.invalidation_key, [42u8; 8]);
    assert_eq!(loaded.entries.len(), 2);
}

#[test]
fn ext_index_cache_returns_none_when_empty() {
    let cache = MemoryFactsCache::new();
    assert!(cache.load_extension_index_cache().is_none());
}

#[test]
fn ext_index_cache_flat_file_round_trip() {
    use filescope_store::flat_file::FlatFileCache;
    use filescope_store::types::CACHE_SCHEMA_VERSION;
    let tmp = tempfile::NamedTempFile::new().unwrap();
    let path = tmp.path().to_path_buf();
    drop(tmp);

    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        cache.store_extension_index_cache(&ExtensionIndexCacheFile {
            invalidation_key: [7u8; 8],
            entries: vec![("a".to_string(), "a.ts".to_string())],
        });
        cache.flush(None);
    }
    {
        let cache = FlatFileCache::open(&path, &CACHE_SCHEMA_VERSION.to_string()).unwrap();
        let loaded = cache.load_extension_index_cache().unwrap();
        assert_eq!(loaded.invalidation_key, [7u8; 8]);
        assert_eq!(loaded.entries.len(), 1);
    }
}
