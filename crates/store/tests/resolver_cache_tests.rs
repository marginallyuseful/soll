//! Tests for the resolver cache methods on FactsCache implementations.
//!
//! Verifies that get_resolution/put_resolution work correctly for both
//! MemoryFactsCache and SqliteFactsCache backends.

use filescope_store::memory::MemoryFactsCache;
use filescope_store::traits::FactsCache;
use filescope_store::CachedResolution;

// ---------------------------------------------------------------------------
// MemoryFactsCache tests
// ---------------------------------------------------------------------------

#[test]
fn resolver_cache_memory_miss_returns_none() {
    let cache = MemoryFactsCache::new();
    let hash = [1u8; 8];
    assert_eq!(cache.get_resolution("./utils", &hash), None);
}

#[test]
fn resolver_cache_memory_put_get_round_trip() {
    let cache = MemoryFactsCache::new();
    let hash = [0xAA; 8];
    let resolution = CachedResolution::Resolved {
        path: "src/utils.ts".to_string(),
    };

    cache.put_resolution("./utils", &hash, &resolution);
    let got = cache.get_resolution("./utils", &hash);
    assert_eq!(got, Some(resolution));
}

#[test]
fn resolver_cache_memory_different_hash_misses() {
    let cache = MemoryFactsCache::new();
    let hash_a = [0x01; 8];
    let hash_b = [0x02; 8];
    let resolution = CachedResolution::External {
        package_name: "react".to_string(),
    };

    cache.put_resolution("react", &hash_a, &resolution);
    // Same specifier, different hash should miss.
    assert_eq!(cache.get_resolution("react", &hash_b), None);
    // Original hash should hit.
    assert_eq!(cache.get_resolution("react", &hash_a), Some(resolution));
}

#[test]
fn resolver_cache_memory_different_specifier_misses() {
    let cache = MemoryFactsCache::new();
    let hash = [0xFF; 8];
    let resolution = CachedResolution::Unresolved;

    cache.put_resolution("./foo", &hash, &resolution);
    // Different specifier, same hash should miss.
    assert_eq!(cache.get_resolution("./bar", &hash), None);
    // Original specifier should hit.
    assert_eq!(cache.get_resolution("./foo", &hash), Some(resolution));
}

#[test]
fn resolver_cache_memory_overwrite_same_key() {
    let cache = MemoryFactsCache::new();
    let hash = [0x42; 8];
    let first = CachedResolution::Unresolved;
    let second = CachedResolution::Resolved {
        path: "src/found.ts".to_string(),
    };

    cache.put_resolution("./dep", &hash, &first);
    cache.put_resolution("./dep", &hash, &second);
    assert_eq!(cache.get_resolution("./dep", &hash), Some(second));
}

#[test]
fn resolver_cache_memory_skip_variant() {
    let cache = MemoryFactsCache::new();
    let hash = [0x10; 8];
    let resolution = CachedResolution::Skip;

    cache.put_resolution("./relative", &hash, &resolution);
    assert_eq!(cache.get_resolution("./relative", &hash), Some(resolution));
}

// ---------------------------------------------------------------------------
// SqliteFactsCache tests
// ---------------------------------------------------------------------------

#[test]
fn resolver_cache_sqlite_miss_returns_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("cache.db");
    let cache =
        filescope_store::sqlite::SqliteFactsCache::open(&db_path, "test").expect("open");
    let hash = [1u8; 8];
    assert_eq!(cache.get_resolution("./utils", &hash), None);
}

#[test]
fn resolver_cache_sqlite_put_get_round_trip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("cache.db");
    let cache =
        filescope_store::sqlite::SqliteFactsCache::open(&db_path, "test").expect("open");
    let hash = [0xAA; 8];
    let resolution = CachedResolution::Resolved {
        path: "src/utils.ts".to_string(),
    };

    cache.put_resolution("./utils", &hash, &resolution);
    // Should be readable before flush (from in-memory buffer).
    let got = cache.get_resolution("./utils", &hash);
    assert_eq!(got, Some(resolution.clone()));

    // Flush and verify persistence by reopening.
    cache.flush(Some("abc123"));
    let cache2 =
        filescope_store::sqlite::SqliteFactsCache::open(&db_path, "test").expect("reopen");
    let got2 = cache2.get_resolution("./utils", &hash);
    assert_eq!(got2, Some(resolution));
}

#[test]
fn resolver_cache_sqlite_different_hash_misses() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("cache.db");
    let cache =
        filescope_store::sqlite::SqliteFactsCache::open(&db_path, "test").expect("open");
    let hash_a = [0x01; 8];
    let hash_b = [0x02; 8];
    let resolution = CachedResolution::External {
        package_name: "react".to_string(),
    };

    cache.put_resolution("react", &hash_a, &resolution);
    assert_eq!(cache.get_resolution("react", &hash_b), None);
    assert_eq!(cache.get_resolution("react", &hash_a), Some(resolution));
}

#[test]
fn resolver_cache_sqlite_schema_version_mismatch_clears_entries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("cache.db");

    // Write with version "v1".
    let cache =
        filescope_store::sqlite::SqliteFactsCache::open(&db_path, "v1").expect("open v1");
    let hash = [0x99; 8];
    let resolution = CachedResolution::Resolved {
        path: "src/a.ts".to_string(),
    };
    cache.put_resolution("./a", &hash, &resolution);
    cache.flush(Some("rev1"));

    // Reopen with version "v2" — entries should be cleared.
    let cache2 =
        filescope_store::sqlite::SqliteFactsCache::open(&db_path, "v2").expect("open v2");
    assert_eq!(cache2.get_resolution("./a", &hash), None);
}
