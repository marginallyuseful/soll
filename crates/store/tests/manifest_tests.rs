use soll_store::manifest::{delete_manifest, list_manifests, read_manifest, write_manifest};
use soll_store::types::Manifest;

#[test]
fn manifest_postcard_round_trip() {
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xAA; 8],
        config_hash: 0,
        entries: vec![
            ("src/app.ts".to_string(), [0x01; 8]),
            ("src/utils.ts".to_string(), [0x02; 8]),
        ],
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };
    let bytes = postcard::to_allocvec(&manifest).unwrap();
    let decoded: Manifest = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(manifest, decoded);
}

#[test]
fn manifest_zstd_round_trip() {
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xBB; 8],
        config_hash: 0,
        entries: (0..1000)
            .map(|i| (format!("src/components/Component{i}.tsx"), [i as u8; 8]))
            .collect(),
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };
    let postcard_bytes = postcard::to_allocvec(&manifest).unwrap();
    let compressed = zstd::encode_all(postcard_bytes.as_slice(), 3).unwrap();
    let decompressed = zstd::decode_all(compressed.as_slice()).unwrap();
    let decoded: Manifest = postcard::from_bytes(&decompressed).unwrap();
    assert_eq!(manifest, decoded);
    assert!(compressed.len() < postcard_bytes.len());
}

#[test]
fn write_and_read_manifest() {
    let dir = tempfile::TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();

    let commit = [0xAA; 20];
    let manifest = Manifest {
        schema_version: 1,
        collector_fingerprint: [0xBB; 8],
        config_hash: 0,
        entries: vec![
            ("src/app.ts".to_string(), [0x01; 8]),
            ("src/utils.ts".to_string(), [0x02; 8]),
        ],
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };

    write_manifest(&manifests_dir, &commit, &manifest).unwrap();
    let loaded = read_manifest(&manifests_dir, &commit).unwrap();
    assert_eq!(manifest, loaded);
}

#[test]
fn read_missing_manifest_returns_none() {
    let dir = tempfile::TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();
    assert!(read_manifest(&manifests_dir, &[0xFF; 20]).is_none());
}

#[test]
fn list_manifests_returns_commit_shas() {
    let dir = tempfile::TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();

    let m = Manifest {
        schema_version: 1,
        collector_fingerprint: [0; 8],
        config_hash: 0,
        entries: vec![],
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };
    let c1 = [0x01; 20];
    let c2 = [0x02; 20];
    write_manifest(&manifests_dir, &c1, &m).unwrap();
    write_manifest(&manifests_dir, &c2, &m).unwrap();

    let listed = list_manifests(&manifests_dir).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.contains(&c1));
    assert!(listed.contains(&c2));
}

#[test]
fn delete_manifest_removes_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let manifests_dir = dir.path().join("manifests");
    std::fs::create_dir_all(&manifests_dir).unwrap();

    let commit = [0xDD; 20];
    let m = Manifest {
        schema_version: 1,
        collector_fingerprint: [0; 8],
        config_hash: 0,
        entries: vec![],
        resolutions: None,
        graph_bytes: None,
        extension_index: None,
        topology_bytes: None,
        interner_strings: None,
        resolution_stamp: None,
    };
    write_manifest(&manifests_dir, &commit, &m).unwrap();
    assert!(delete_manifest(&manifests_dir, &commit).unwrap());
    assert!(read_manifest(&manifests_dir, &commit).is_none());
    // Delete again should return false (already gone).
    assert!(!delete_manifest(&manifests_dir, &commit).unwrap());
}
