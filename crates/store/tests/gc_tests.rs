use soll_store::blob_store::BlobStore;
use soll_store::gc::{collect_cache_info, reachability_gc};
use soll_store::manifest::write_manifest;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage, Manifest};
use tempfile::TempDir;

fn make_fact(hash: [u8; 8]) -> CachedFileFact {
    CachedFileFact {
        path: String::new(),
        content_hash: hash,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xAA; 8],
    }
}

fn make_store(dir: &TempDir, name: &str) -> BlobStore {
    BlobStore::open(dir.path().join(name)).unwrap()
}

fn make_manifests_dir(dir: &TempDir, name: &str) -> std::path::PathBuf {
    let p = dir.path().join(name);
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn reachability_gc_removes_unreferenced_blobs() {
    let dir = TempDir::new().unwrap();
    let store = make_store(&dir, "blobs");
    let manifests_dir = make_manifests_dir(&dir, "manifests");

    // Store 3 blobs.
    store.put(&make_fact([0x01; 8]));
    store.put(&make_fact([0x02; 8]));
    store.put(&make_fact([0x03; 8]));
    store.flush().unwrap();
    assert_eq!(store.count().unwrap(), 3);

    // Write a manifest referencing only blobs 0x01 and 0x02.
    let commit: [u8; 20] = [0xAB; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xAA; 8],
        config_hash: 0,
        entries: vec![
            ("src/a.ts".to_string(), [0x01; 8]),
            ("src/b.ts".to_string(), [0x02; 8]),
        ],
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };
    write_manifest(&manifests_dir, &commit, &manifest).unwrap();

    // Run GC — blob 0x03 is unreferenced.
    let removed = reachability_gc(&store, &manifests_dir).unwrap();

    assert_eq!(removed, 1, "exactly one blob should be removed");
    assert_eq!(store.count().unwrap(), 2, "two blobs should remain");
    assert!(store.get(&[0x01; 8]).is_some());
    assert!(store.get(&[0x02; 8]).is_some());
    assert!(store.get(&[0x03; 8]).is_none());
}

#[test]
fn reachability_gc_no_orphans() {
    let dir = TempDir::new().unwrap();
    let store = make_store(&dir, "blobs");
    let manifests_dir = make_manifests_dir(&dir, "manifests");

    // Store 1 blob.
    store.put(&make_fact([0x42; 8]));
    store.flush().unwrap();
    assert_eq!(store.count().unwrap(), 1);

    // Write a manifest that references that blob.
    let commit: [u8; 20] = [0xCC; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xAA; 8],
        config_hash: 0,
        entries: vec![("src/x.ts".to_string(), [0x42; 8])],
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };
    write_manifest(&manifests_dir, &commit, &manifest).unwrap();

    // GC should remove nothing.
    let removed = reachability_gc(&store, &manifests_dir).unwrap();

    assert_eq!(
        removed, 0,
        "no blobs should be removed when all are referenced"
    );
    assert_eq!(store.count().unwrap(), 1);
    assert!(store.get(&[0x42; 8]).is_some());
}

#[test]
fn collect_cache_info_reports_counts() {
    let dir = TempDir::new().unwrap();
    let store = make_store(&dir, "blobs");
    let manifests_dir = make_manifests_dir(&dir, "manifests");
    // Packs dir exists but is empty.
    let packs_dir = make_manifests_dir(&dir, "packs");

    // Store 2 blobs.
    store.put(&make_fact([0x10; 8]));
    store.put(&make_fact([0x20; 8]));
    store.flush().unwrap();

    // Write a manifest that references only blob 0x10.
    let commit: [u8; 20] = [0xDD; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xAA; 8],
        config_hash: 0,
        entries: vec![("src/a.ts".to_string(), [0x10; 8])],
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };
    write_manifest(&manifests_dir, &commit, &manifest).unwrap();

    let info = collect_cache_info(&store, &manifests_dir, &packs_dir).unwrap();

    assert_eq!(info.manifest_count, 1);
    assert_eq!(info.blob_count, 2);
    assert_eq!(info.pack_count, 0);
    assert_eq!(info.unreferenced_blobs, 1, "blob 0x20 is unreferenced");
}
