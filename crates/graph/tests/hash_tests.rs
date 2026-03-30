use std::path::PathBuf;

use filescope_core::vfs::OsFs;
use filescope_core::{FileId, Interner};
use filescope_graph::hash::hash_graph_files;
use filescope_graph::types::{ContentHash, FileNode, ImportGraph};

#[test]
fn content_hash_from_file_reads_and_hashes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.ts");
    std::fs::write(&path, "export const x = 1;").unwrap();

    let hash = ContentHash::from_file(&path, &OsFs).unwrap();
    let expected = ContentHash::from_bytes(b"export const x = 1;");
    assert_eq!(hash, expected);
}

#[test]
fn content_hash_from_file_nonexistent_returns_error() {
    let result = ContentHash::from_file(std::path::Path::new("/nonexistent/file.ts"), &OsFs);
    assert!(result.is_err());
}

#[test]
fn content_hash_to_hex_length() {
    let hash = ContentHash::from_bytes(b"hello");
    let hex = hash.to_hex();
    // xxHash3-64 produces 8 bytes = 16 hex chars
    assert_eq!(hex.len(), 16);
}

#[test]
fn content_hash_to_hex_deterministic() {
    let a = ContentHash::from_bytes(b"test data");
    let b = ContentHash::from_bytes(b"test data");
    assert_eq!(a.to_hex(), b.to_hex());
}

#[test]
fn content_hash_to_hex_different_data() {
    let a = ContentHash::from_bytes(b"file A");
    let b = ContentHash::from_bytes(b"file B");
    assert_ne!(a.to_hex(), b.to_hex());
}

#[test]
fn content_hash_to_hex_is_lowercase_hex() {
    let hash = ContentHash::from_bytes(b"abc");
    let hex = hash.to_hex();
    assert!(hex
        .chars()
        .all(|c| c.is_ascii_hexdigit() && !c.is_uppercase()));
}

#[test]
fn content_hash_known_xxh3_value() {
    // xxHash3-64("hello world") — verified against the xxhash-rust reference implementation.
    // xxh3_64 of b"hello world" = 0x9a11397cf6a5a6e6 (little-endian bytes).
    let hash = ContentHash::from_bytes(b"hello world");
    let expected = xxhash_rust::xxh3::xxh3_64(b"hello world").to_le_bytes();
    let expected_hex: String = expected.iter().map(|b| format!("{:02x}", b)).collect();
    assert_eq!(hash.to_hex(), expected_hex);
    // Must be non-zero and 16 hex chars long.
    assert_eq!(hash.to_hex().len(), 16);
    assert_ne!(hash.to_hex(), "0000000000000000");
}

#[test]
fn content_hash_hash_graph_files_computes_all() {
    let dir = tempfile::tempdir().unwrap();

    let path_a = dir.path().join("a.ts");
    let path_b = dir.path().join("b.ts");
    std::fs::write(&path_a, "const a = 1;").unwrap();
    std::fs::write(&path_b, "const b = 2;").unwrap();

    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let id_a = FileId::new(interner.intern(path_a.to_str().unwrap()));
    let id_b = FileId::new(interner.intern(path_b.to_str().unwrap()));

    graph.add_node(FileNode {
        file_id: id_a,
        path: path_a.clone(),
        is_test_file: false,
    });
    graph.add_node(FileNode {
        file_id: id_b,
        path: path_b.clone(),
        is_test_file: false,
    });

    let hashes = hash_graph_files(&graph, &OsFs);

    assert_eq!(hashes.len(), 2);
    assert_eq!(hashes[&id_a], ContentHash::from_bytes(b"const a = 1;"));
    assert_eq!(hashes[&id_b], ContentHash::from_bytes(b"const b = 2;"));
}

#[test]
fn content_hash_hash_graph_files_skips_missing() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let id = FileId::new(interner.intern("/nonexistent/missing.ts"));
    graph.add_node(FileNode {
        file_id: id,
        path: PathBuf::from("/nonexistent/missing.ts"),
        is_test_file: false,
    });

    let hashes = hash_graph_files(&graph, &OsFs);
    assert!(hashes.is_empty());
}

#[test]
fn content_hash_hash_graph_files_empty_graph() {
    let graph = ImportGraph::new();
    let hashes = hash_graph_files(&graph, &OsFs);
    assert!(hashes.is_empty());
}
