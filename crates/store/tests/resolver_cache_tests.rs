//! Tests for the resolver cache methods on FactsCache implementations.
//!
//! Verifies that get_resolution/put_resolution work correctly for both
//! MemoryFactsCache and RedbFactsCache backends using ResolutionCacheKey.

use filescope_store::memory::MemoryFactsCache;
use filescope_store::traits::FactsCache;
use filescope_store::{CachedResolution, ResolutionCacheKey};

fn make_key(reducer: &str, specifier: &str, dir: &str) -> ResolutionCacheKey {
    ResolutionCacheKey {
        reducer_name: reducer.to_string(),
        specifier: specifier.to_string(),
        from_dir: dir.to_string(),
        context_fingerprint: None,
    }
}

fn make_key_with_fp(reducer: &str, specifier: &str, dir: &str, fp: [u8; 8]) -> ResolutionCacheKey {
    ResolutionCacheKey {
        reducer_name: reducer.to_string(),
        specifier: specifier.to_string(),
        from_dir: dir.to_string(),
        context_fingerprint: Some(fp),
    }
}

// ---------------------------------------------------------------------------
// MemoryFactsCache tests
// ---------------------------------------------------------------------------

#[test]
fn resolver_cache_memory_miss_returns_none() {
    let cache = MemoryFactsCache::new();
    let key = make_key("ExtensionProbe", "./utils", "src");
    assert_eq!(cache.get_resolution(&key), None);
}

#[test]
fn resolver_cache_memory_put_get_round_trip() {
    let cache = MemoryFactsCache::new();
    let key = make_key("ExtensionProbe", "./utils", "src");
    let resolution = CachedResolution::Resolved {
        path: "src/utils.ts".to_string(),
    };

    cache.put_resolution(&key, &resolution);
    let got = cache.get_resolution(&key);
    assert_eq!(got, Some(resolution));
}

#[test]
fn resolver_cache_memory_different_dir_misses() {
    let cache = MemoryFactsCache::new();
    let key_a = make_key("ExtensionProbe", "./utils", "src/a");
    let key_b = make_key("ExtensionProbe", "./utils", "src/b");
    let resolution = CachedResolution::Resolved {
        path: "src/a/utils.ts".to_string(),
    };

    cache.put_resolution(&key_a, &resolution);
    // Same specifier, different dir should miss.
    assert_eq!(cache.get_resolution(&key_b), None);
    // Original key should hit.
    assert_eq!(cache.get_resolution(&key_a), Some(resolution));
}

#[test]
fn resolver_cache_memory_different_reducer_misses() {
    let cache = MemoryFactsCache::new();
    let key_ext = make_key("ExtensionProbe", "react", "src");
    let key_ws = make_key("Workspace", "react", "src");
    let resolution = CachedResolution::External {
        package_name: "react".to_string(),
    };

    cache.put_resolution(&key_ws, &resolution);
    // Same specifier+dir, different reducer should miss.
    assert_eq!(cache.get_resolution(&key_ext), None);
    // Original key should hit.
    assert_eq!(cache.get_resolution(&key_ws), Some(resolution));
}

#[test]
fn resolver_cache_memory_different_specifier_misses() {
    let cache = MemoryFactsCache::new();
    let key_foo = make_key("ExtensionProbe", "./foo", "src");
    let key_bar = make_key("ExtensionProbe", "./bar", "src");
    let resolution = CachedResolution::Unresolved;

    cache.put_resolution(&key_foo, &resolution);
    assert_eq!(cache.get_resolution(&key_bar), None);
    assert_eq!(cache.get_resolution(&key_foo), Some(resolution));
}

#[test]
fn resolver_cache_memory_fingerprint_mismatch_misses() {
    let cache = MemoryFactsCache::new();
    let key_fp1 = make_key_with_fp("ExtensionProbe", "./utils", "src", [0x01; 8]);
    let key_fp2 = make_key_with_fp("ExtensionProbe", "./utils", "src", [0x02; 8]);
    let resolution = CachedResolution::Resolved {
        path: "src/utils.ts".to_string(),
    };

    cache.put_resolution(&key_fp1, &resolution);
    // Same everything except fingerprint should miss.
    assert_eq!(cache.get_resolution(&key_fp2), None);
    // Original should hit.
    assert_eq!(cache.get_resolution(&key_fp1), Some(resolution));
}

#[test]
fn resolver_cache_memory_overwrite_same_key() {
    let cache = MemoryFactsCache::new();
    let key = make_key("ExtensionProbe", "./dep", "src");
    let first = CachedResolution::Unresolved;
    let second = CachedResolution::Resolved {
        path: "src/found.ts".to_string(),
    };

    cache.put_resolution(&key, &first);
    cache.put_resolution(&key, &second);
    assert_eq!(cache.get_resolution(&key), Some(second));
}

#[test]
fn resolver_cache_memory_skip_variant() {
    let cache = MemoryFactsCache::new();
    let key = make_key("ExtensionProbe", "./relative", "src");
    let resolution = CachedResolution::Skip;

    cache.put_resolution(&key, &resolution);
    assert_eq!(cache.get_resolution(&key), Some(resolution));
}

// ---------------------------------------------------------------------------
// RedbFactsCache tests
// ---------------------------------------------------------------------------

#[test]
fn resolver_cache_redb_miss_returns_none() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("cache.redb");
    let cache = filescope_store::redb_cache::RedbFactsCache::open(&db_path, "test").expect("open");
    let key = make_key("ExtensionProbe", "./utils", "src");
    assert_eq!(cache.get_resolution(&key), None);
}

#[test]
fn resolver_cache_redb_put_get_round_trip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("cache.redb");
    let cache = filescope_store::redb_cache::RedbFactsCache::open(&db_path, "test").expect("open");
    let key = make_key("ExtensionProbe", "./utils", "src");
    let resolution = CachedResolution::Resolved {
        path: "src/utils.ts".to_string(),
    };

    cache.put_resolution(&key, &resolution);
    let got = cache.get_resolution(&key);
    assert_eq!(got, Some(resolution.clone()));

    // Flush and verify persistence by reopening.
    cache.flush(Some("abc123"));
    drop(cache);
    let cache2 =
        filescope_store::redb_cache::RedbFactsCache::open(&db_path, "test").expect("reopen");
    let got2 = cache2.get_resolution(&key);
    assert_eq!(got2, Some(resolution));
}

#[test]
fn resolver_cache_redb_different_dir_misses() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("cache.redb");
    let cache = filescope_store::redb_cache::RedbFactsCache::open(&db_path, "test").expect("open");
    let key_a = make_key("ExtensionProbe", "./utils", "src/a");
    let key_b = make_key("ExtensionProbe", "./utils", "src/b");
    let resolution = CachedResolution::Resolved {
        path: "src/a/utils.ts".to_string(),
    };

    cache.put_resolution(&key_a, &resolution);
    assert_eq!(cache.get_resolution(&key_b), None);
    assert_eq!(cache.get_resolution(&key_a), Some(resolution));
}

#[test]
fn resolver_cache_redb_schema_version_mismatch_clears_entries() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("cache.redb");

    let cache = filescope_store::redb_cache::RedbFactsCache::open(&db_path, "v1").expect("open v1");
    let key = make_key("ExtensionProbe", "./a", "src");
    let resolution = CachedResolution::Resolved {
        path: "src/a.ts".to_string(),
    };
    cache.put_resolution(&key, &resolution);
    cache.flush(Some("rev1"));
    drop(cache);

    let cache2 =
        filescope_store::redb_cache::RedbFactsCache::open(&db_path, "v2").expect("open v2");
    assert_eq!(cache2.get_resolution(&key), None);
}
