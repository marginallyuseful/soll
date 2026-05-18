//! SEG-013 integration tests: reprepare() is wired at brainstorm-F entry
//! points (napi build/rebuild, GC start) so writes from one SegmentStore
//! handle become visible to another in the same workspace after a rescan.
//!
//! The unit-level reprepare/debounce behavior is covered by
//! `segment_store_reprepare_tests`. These tests focus on the entry-point
//! integration: that two store handles rooted at the same packs/ directory
//! converge after reprepare(), which is the contract callers in
//! `crates/napi/src/graph_api.rs` and `crates/store/src/gc.rs` rely on.

use soll_store::segment::store::SegmentStore;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
use tempfile::TempDir;

fn make_fact(hash: [u8; 8], path: &str) -> CachedFileFact {
    CachedFileFact {
        path: path.to_string(),
        content_hash: hash,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xAA; 8],
    }
}

/// Two SegmentStore handles share the same `<root>/packs/` directory.
///
/// `writer` adds a fact and flushes; `reader` does not see it until
/// `reprepare()` runs. After `reprepare()` the new segment is loaded and
/// the fact is readable. This is the exact contract the napi `build` /
/// `rebuild` and `reachability_gc` entry points depend on.
#[test]
fn reprepare_picks_up_segments_written_by_another_handle() {
    let tmp = TempDir::new().unwrap();
    let writer = SegmentStore::open(tmp.path()).unwrap();
    let reader = SegmentStore::open(tmp.path()).unwrap();

    let key = [0x42u8; 8];
    let fact = make_fact(key, "src/lib.rs");

    BlobCache::put(&*writer, &fact);
    BlobCache::flush(&*writer).expect("flush should succeed");

    assert!(
        BlobCache::get(&*reader, &key).is_none(),
        "stale reader must not yet see the new segment"
    );

    let loaded = reader
        .reprepare()
        .expect("reprepare should succeed on a clean packs/ dir");
    assert!(
        loaded >= 1,
        "reprepare should report at least one newly loaded segment, got {loaded}"
    );

    assert!(
        BlobCache::get(&*reader, &key).is_some(),
        "reader must see the writer's fact after reprepare"
    );
}

/// `reachability_gc` calls `reprepare()` at its entry, so a GC pass run after
/// another handle has flushed sees the fresh keys when computing reachability.
///
/// Regression guard: without the SEG-013 reprepare call, the GC pass would
/// observe a stale `iter_all_keys()` and either do no work (best case) or
/// tombstone reachable keys that exist only in the other handle's segments.
#[test]
fn reachability_gc_observes_segments_written_by_another_handle() {
    use soll_store::gc::reachability_gc;
    use soll_store::manifest::write_manifest;
    use soll_store::types::Manifest;

    let tmp = TempDir::new().unwrap();
    let manifests_dir = tmp.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();

    let writer = SegmentStore::open(tmp.path()).unwrap();
    let gc_store = SegmentStore::open(tmp.path()).unwrap();

    let keep_key = [0x01u8; 8];
    let orphan_key = [0x02u8; 8];
    BlobCache::put(&*writer, &make_fact(keep_key, "src/a.ts"));
    BlobCache::put(&*writer, &make_fact(orphan_key, "src/b.ts"));
    BlobCache::flush(&*writer).expect("flush should succeed");

    let commit = [0xCDu8; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xAA; 8],
        config_hash: 0,
        entries: vec![("src/a.ts".to_string(), keep_key)],
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
    };
    write_manifest(&manifests_dir, &commit, &manifest).unwrap();

    let removed = reachability_gc(&gc_store, &manifests_dir)
        .expect("reachability_gc should succeed and reprepare on entry");

    assert_eq!(
        removed, 1,
        "GC must observe the orphan key written by the other handle and schedule it for removal"
    );
}
