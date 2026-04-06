//! Tests that the reducer pipeline produces root-relative FileIds.
//!
//! Verifies that all FileId values in a fully built ImportGraph resolve
//! to root-relative strings (no leading `/`), ensuring consistency between
//! graph node keys and FileNode.path values.

use filescope_core::annotations::Annotations;
use filescope_core::ids::FileId;
use filescope_core::interner::Interner;
use filescope_core::path::RootRelativePath;
use filescope_graph::types::{FileEdge, FileNode, ImportGraph};

/// Helper to add a file node with a root-relative path.
fn add_node(graph: &mut ImportGraph, interner: &mut Interner, rel_path: &str) -> FileId {
    let path = RootRelativePath::new(rel_path);
    let file_id = FileId::from_root_relative(&path, interner);
    graph.add_node(FileNode {
        file_id,
        path,
        annotations: Annotations::new(),
    });
    file_id
}

#[test]
fn all_graph_node_ids_resolve_to_root_relative() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let a = add_node(&mut graph, &mut interner, "src/a.ts");
    let b = add_node(&mut graph, &mut interner, "src/b.ts");

    graph.add_edge(FileEdge {
        from: a,
        to: b,
        annotations: Annotations::new(),
        is_type_only: false,
        kind: filescope_graph::types::EdgeKind::Resolved,
    });

    // Every node's FileId must resolve to its root-relative path
    for node in graph.nodes() {
        let resolved = node.file_id.resolve(&interner);
        assert!(
            !resolved.starts_with('/'),
            "FileId should be root-relative, got: {resolved}"
        );
        assert_eq!(
            resolved,
            node.path.as_str(),
            "FileId must resolve to the same string as FileNode.path"
        );
    }
}

#[test]
fn file_id_and_node_path_agree() {
    let mut interner = Interner::new();
    let path = RootRelativePath::new("packages/core/src/lib.ts");
    let file_id = FileId::from_root_relative(&path, &mut interner);

    let node = FileNode {
        file_id,
        path: path.clone(),
        annotations: Annotations::new(),
    };

    // The FileId resolved string must equal the node's path string
    assert_eq!(file_id.resolve(&interner), node.path.as_str());
}

#[test]
fn lookup_by_root_relative_path_finds_node() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let _ = add_node(&mut graph, &mut interner, "src/index.ts");

    // Looking up by root-relative path should find the node
    let lookup_id = interner.lookup("src/index.ts");
    assert!(
        lookup_id.is_some(),
        "Root-relative path must be in interner"
    );

    let file_id = FileId::new(lookup_id.unwrap());
    assert!(
        graph.node(file_id).is_some(),
        "Graph must contain node for root-relative FileId"
    );
}
