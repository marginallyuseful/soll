//! Tests for affected-set traversal through chunk nodes.
//!
//! Verifies that `AffectedSet::compute` correctly propagates through
//! chunk nodes (annotated with `kind: "chunk"`) to find affected tests.

use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::path::RootRelativePath;
use soll_core::{FileId, Interner};
use soll_graph::affected::AffectedSet;
use soll_graph::chunk_merge::merge_chunk_overlay;
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_store::chunk_overlay::{ChunkEntry, ChunkOverlay};

/// Helper: intern a path and create a FileNode.
fn add_node(graph: &mut ImportGraph, interner: &mut Interner, path: &str) -> FileId {
    let file_id = FileId::new(interner.intern(path));
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new(path),
        annotations: Annotations::new(),
    });
    file_id
}

/// Helper: add a directed edge with no symbol flow.
fn add_edge(graph: &mut ImportGraph, from: FileId, to: FileId) {
    graph.add_edge(FileEdge {
        from,
        to,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
    });
}

#[test]
fn merge_adds_chunk_nodes_and_edges() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let _cart_fid = add_node(&mut graph, &mut interner, "src/cart.ts");

    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![ChunkEntry {
            chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
            content_hash: [0xaa; 8],
            source_files: vec!["src/cart.ts".to_owned()],
        }],
    };

    merge_chunk_overlay(&mut graph, &mut interner, &overlay);

    // Chunk node exists with kind annotation.
    let chunk_id = interner.lookup("dist/assets/checkout-a1b2.js").unwrap();
    let chunk_node = graph.node(FileId::new(chunk_id)).unwrap();
    const KIND_KEY: AnnotationKey<String> = AnnotationKey::new("kind", TypeTag::String);
    const HASH_KEY: AnnotationKey<[u8; 8]> =
        AnnotationKey::new("content_hash", TypeTag::ContentHash8);

    let kind: String = chunk_node.annotations.get(&KIND_KEY).unwrap();
    assert_eq!(kind, "chunk");

    // Content hash stored.
    let hash: [u8; 8] = chunk_node.annotations.get(&HASH_KEY).unwrap();
    assert_eq!(hash, [0xaa; 8]);

    // Edge from chunk → source file exists.
    let chunk_fid = FileId::new(chunk_id);
    let edges: Vec<_> = graph.imports(chunk_fid).collect();
    assert_eq!(edges.len(), 1);
}

#[test]
fn affected_traverses_through_chunk_to_test() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    // Source file.
    let cart_fid = add_node(&mut graph, &mut interner, "src/cart.ts");

    // Test file.
    let test_fid = add_node(&mut graph, &mut interner, "e2e/checkout.spec.ts");

    // Merge chunk overlay: chunk imports src/cart.ts.
    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![ChunkEntry {
            chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
            content_hash: [0xaa; 8],
            source_files: vec!["src/cart.ts".to_owned()],
        }],
    };
    merge_chunk_overlay(&mut graph, &mut interner, &overlay);

    // Add test→chunk edge (simulates what the fixture would do after recording).
    let chunk_sym = interner.lookup("dist/assets/checkout-a1b2.js").unwrap();
    let chunk_fid = FileId::new(chunk_sym);
    add_edge(&mut graph, test_fid, chunk_fid);

    // Affected set from changed src/cart.ts should include the test.
    let affected = AffectedSet::compute(&[cart_fid], &graph);
    assert!(
        affected.is_affected(test_fid),
        "test should be affected via chunk"
    );
    assert!(affected.is_affected(chunk_fid), "chunk should be affected");
}

#[test]
fn unrelated_change_does_not_affect_test_via_chunk() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let _cart_fid = add_node(&mut graph, &mut interner, "src/cart.ts");
    let unrelated_fid = add_node(&mut graph, &mut interner, "src/unrelated.ts");
    let test_fid = add_node(&mut graph, &mut interner, "e2e/checkout.spec.ts");

    let overlay = ChunkOverlay {
        schema_version: 1,
        chunks: vec![ChunkEntry {
            chunk_path: "dist/assets/checkout-a1b2.js".to_owned(),
            content_hash: [0xaa; 8],
            source_files: vec!["src/cart.ts".to_owned()],
        }],
    };
    merge_chunk_overlay(&mut graph, &mut interner, &overlay);

    let chunk_sym = interner.lookup("dist/assets/checkout-a1b2.js").unwrap();
    let chunk_fid = FileId::new(chunk_sym);
    add_edge(&mut graph, test_fid, chunk_fid);

    // Change unrelated file — test should NOT be affected.
    let affected = AffectedSet::compute(&[unrelated_fid], &graph);
    assert!(!affected.is_affected(test_fid));
}

#[test]
fn full_replacement_clears_old_chunk_nodes() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let _cart_fid = add_node(&mut graph, &mut interner, "src/cart.ts");

    // First overlay.
    let overlay1 = ChunkOverlay {
        schema_version: 1,
        chunks: vec![ChunkEntry {
            chunk_path: "dist/assets/old-chunk.js".to_owned(),
            content_hash: [0x11; 8],
            source_files: vec!["src/cart.ts".to_owned()],
        }],
    };
    merge_chunk_overlay(&mut graph, &mut interner, &overlay1);
    assert!(interner.lookup("dist/assets/old-chunk.js").is_some());
    let old_fid = FileId::new(interner.lookup("dist/assets/old-chunk.js").unwrap());
    assert!(graph.node(old_fid).is_some());

    // Second overlay (full replacement — old chunk should be gone).
    let overlay2 = ChunkOverlay {
        schema_version: 1,
        chunks: vec![ChunkEntry {
            chunk_path: "dist/assets/new-chunk.js".to_owned(),
            content_hash: [0x22; 8],
            source_files: vec!["src/cart.ts".to_owned()],
        }],
    };
    merge_chunk_overlay(&mut graph, &mut interner, &overlay2);

    // Old chunk node removed from graph.
    assert!(
        graph.node(old_fid).is_none(),
        "old chunk node should be removed"
    );
    // New chunk node exists.
    let new_fid = FileId::new(interner.lookup("dist/assets/new-chunk.js").unwrap());
    assert!(graph.node(new_fid).is_some());
}
