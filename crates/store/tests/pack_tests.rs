use soll_store::manifest::{read_manifest, write_manifest};
use soll_store::pack::{export_pack, import_pack};
use soll_store::segment::store::SegmentStore;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage, Manifest};
use std::sync::Arc;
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

fn make_store(dir: &TempDir, name: &str) -> Arc<SegmentStore> {
    let root = dir.path().join(name);
    std::fs::create_dir_all(&root).unwrap();
    SegmentStore::open(&root).unwrap()
}

fn make_manifests_dir(dir: &TempDir, name: &str) -> std::path::PathBuf {
    let p = dir.path().join(name);
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn full_pack_round_trip() {
    let dir = TempDir::new().unwrap();
    let src_store = make_store(&dir, "src_blobs");
    let manifests_dir = make_manifests_dir(&dir, "manifests");

    let commit: [u8; 20] = [0x01; 20];

    // Insert two blobs into the source store.
    let fact_a = make_fact([0x01; 8]);
    let fact_b = make_fact([0x02; 8]);
    BlobCache::put(&*src_store, &fact_a);
    BlobCache::put(&*src_store, &fact_b);
    BlobCache::flush(&*src_store).unwrap();

    // Write a manifest covering both blobs.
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
    };
    write_manifest(&manifests_dir, &commit, &manifest).unwrap();

    // Export a full pack (no base).
    // Name the file with the commit hex so import_pack can derive the manifest commit.
    let pack_path = dir
        .path()
        .join("0101010101010101010101010101010101010101.pack");
    export_pack(&*src_store, &manifests_dir, &commit, None, &pack_path).unwrap();
    assert!(pack_path.exists());

    // Import into a fresh destination store.
    let dst_store = make_store(&dir, "dst_blobs");
    let dst_manifests = make_manifests_dir(&dir, "dst_manifests");
    import_pack(&*dst_store, &dst_manifests, &pack_path).unwrap();

    // Both blobs must be present in destination.
    assert!(BlobCache::get(&*dst_store, &[0x01; 8]).is_some());
    assert!(BlobCache::get(&*dst_store, &[0x02; 8]).is_some());

    // Manifest must be written to destination.
    let loaded = read_manifest(&dst_manifests, &commit);
    assert!(loaded.is_some());
    let loaded = loaded.unwrap();
    assert_eq!(loaded.entries.len(), 2);
}

#[test]
fn thin_pack_excludes_base_blobs() {
    let dir = TempDir::new().unwrap();
    let src_store = make_store(&dir, "src_blobs");
    let manifests_dir = make_manifests_dir(&dir, "manifests");

    let base_commit: [u8; 20] = [0xBB; 20];
    let head_commit: [u8; 20] = [0xCC; 20];

    // Store three blobs.
    for hash in [[0x01u8; 8], [0x02u8; 8], [0x03u8; 8]] {
        BlobCache::put(&*src_store, &make_fact(hash));
    }
    BlobCache::flush(&*src_store).unwrap();

    // Base manifest: blobs 0x01 and 0x02.
    let base_manifest = Manifest {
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
    };
    write_manifest(&manifests_dir, &base_commit, &base_manifest).unwrap();

    // Head manifest: blobs 0x01 and 0x03 (0x02 dropped, 0x03 added).
    let head_manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xAA; 8],
        config_hash: 0,
        entries: vec![
            ("src/a.ts".to_string(), [0x01; 8]),
            ("src/c.ts".to_string(), [0x03; 8]),
        ],
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
    };
    write_manifest(&manifests_dir, &head_commit, &head_manifest).unwrap();

    // Export thin pack: head minus base.
    // Name the file with the head commit hex so import_pack derives the manifest commit.
    let pack_path = dir
        .path()
        .join("cccccccccccccccccccccccccccccccccccccccc.pack");
    export_pack(
        &*src_store,
        &manifests_dir,
        &head_commit,
        Some(&base_commit),
        &pack_path,
    )
    .unwrap();

    // Import into destination that already has blob 0x01.
    let dst_store = make_store(&dir, "dst_blobs");
    BlobCache::put(&*dst_store, &make_fact([0x01; 8]));
    BlobCache::flush(&*dst_store).unwrap();
    let dst_manifests = make_manifests_dir(&dir, "dst_manifests");
    import_pack(&*dst_store, &dst_manifests, &pack_path).unwrap();

    // 0x01: pre-existing in destination — must still be there.
    assert!(BlobCache::get(&*dst_store, &[0x01; 8]).is_some());
    // 0x03: imported from thin pack.
    assert!(BlobCache::get(&*dst_store, &[0x03; 8]).is_some());
    // 0x02: excluded by base — thin pack did not carry it. Destination never
    //       had 0x02, so it should remain absent.
    assert!(BlobCache::get(&*dst_store, &[0x02; 8]).is_none());
}

#[test]
fn import_pack_rejects_wrong_magic() {
    let dir = TempDir::new().unwrap();
    let store = make_store(&dir, "blobs");
    let manifests = make_manifests_dir(&dir, "manifests");
    let bad_path = dir.path().join("bad.pack");
    std::fs::write(&bad_path, b"BADMAGIC\x01\x00\x00\x00somedata").unwrap();
    let result = import_pack(&*store, &manifests, &bad_path);
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(err.contains("magic"), "expected magic error, got: {err}");
}

#[test]
fn import_pack_rejects_wrong_version() {
    let dir = TempDir::new().unwrap();
    let store = make_store(&dir, "blobs");
    let manifests = make_manifests_dir(&dir, "manifests");
    let bad_path = dir.path().join("bad_ver.pack");
    // Correct magic, version = 99 (u32 LE).
    let mut data = b"FSCPACK\0".to_vec();
    data.extend_from_slice(&99u32.to_le_bytes());
    data.extend_from_slice(b"garbage");
    std::fs::write(&bad_path, &data).unwrap();
    let result = import_pack(&*store, &manifests, &bad_path);
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(
        err.contains("version"),
        "expected version error, got: {err}"
    );
}
