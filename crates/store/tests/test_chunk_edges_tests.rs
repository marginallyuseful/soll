use soll_store::test_chunk_edges::{EdgeStore, TestChunkEdge};

#[test]
fn append_and_load_single_edge() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("edges");

    let edge = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xaa; 8],
        source_files: vec!["src/cart.ts".to_owned(), "src/checkout.tsx".to_owned()],
        recorded_urls: vec!["/assets/checkout-a1b2.js".to_owned()],
    };

    EdgeStore::append(&store_path, &edge).unwrap();
    let edges = EdgeStore::load(&store_path).unwrap();

    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].test_path, "e2e/checkout.spec.ts::chromium");
    assert_eq!(edges[0].source_files.len(), 2);
}

#[test]
fn load_deduplicates_last_write_wins() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("edges");

    let edge1 = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xaa; 8],
        source_files: vec!["src/cart.ts".to_owned()],
        recorded_urls: vec!["/assets/checkout-a1b2.js".to_owned()],
    };
    let edge2 = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xbb; 8], // different chunk hash
        source_files: vec!["src/cart.ts".to_owned(), "src/new.ts".to_owned()],
        recorded_urls: vec!["/assets/checkout-c3d4.js".to_owned()],
    };

    EdgeStore::append(&store_path, &edge1).unwrap();
    EdgeStore::append(&store_path, &edge2).unwrap();
    let edges = EdgeStore::load(&store_path).unwrap();

    // Last write wins for same (test_path, chunk_path) key.
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].chunk_content_hash, [0xbb; 8]);
    assert_eq!(edges[0].source_files.len(), 2);
}

#[test]
fn compact_prunes_deleted_tests() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("edges");

    let edge1 = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xaa; 8],
        source_files: vec!["src/cart.ts".to_owned()],
        recorded_urls: vec![],
    };
    let edge2 = TestChunkEdge {
        test_path: "e2e/deleted.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/vendor.js".to_owned(),
        test_content_hash: [0x22; 8],
        chunk_content_hash: [0xbb; 8],
        source_files: vec!["src/vendor.ts".to_owned()],
        recorded_urls: vec![],
    };

    EdgeStore::append(&store_path, &edge1).unwrap();
    EdgeStore::append(&store_path, &edge2).unwrap();

    // Only checkout test still exists.
    let current_tests: Vec<String> = vec!["e2e/checkout.spec.ts::chromium".to_owned()];
    EdgeStore::compact(&store_path, &current_tests).unwrap();

    let edges = EdgeStore::load(&store_path).unwrap();
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].test_path, "e2e/checkout.spec.ts::chromium");
}

#[test]
fn load_returns_empty_for_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("nonexistent");
    let edges = EdgeStore::load(&store_path).unwrap();
    assert!(edges.is_empty());
}

#[test]
fn multiple_chunks_per_test_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let store_path = dir.path().join("edges");

    let edge1 = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xaa; 8],
        source_files: vec!["src/cart.ts".to_owned()],
        recorded_urls: vec![],
    };
    let edge2 = TestChunkEdge {
        test_path: "e2e/checkout.spec.ts::chromium".to_owned(),
        chunk_path: "dist/assets/vendor-c3d4.js".to_owned(), // different chunk
        test_content_hash: [0x11; 8],
        chunk_content_hash: [0xbb; 8],
        source_files: vec!["node_modules/react/index.js".to_owned()],
        recorded_urls: vec![],
    };

    EdgeStore::append(&store_path, &edge1).unwrap();
    EdgeStore::append(&store_path, &edge2).unwrap();
    let edges = EdgeStore::load(&store_path).unwrap();

    // Different chunk paths → two distinct edges.
    assert_eq!(edges.len(), 2);
}
