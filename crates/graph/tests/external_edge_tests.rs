//! Tests for ExternalNode, ExternalEdge, and the ImportGraph reverse indices.

use filescope_core::ids::FileId;
use filescope_core::interner::{Interner, InternerExt};
use filescope_core::path::RootRelativePath;
use filescope_graph::types::{EdgeKind, ExternalNode, FileEdge, FileNode, ImportGraph};
use std::path::PathBuf;

fn make_file_id(interner: &mut Interner, path: &str) -> FileId {
    FileId::new(interner.intern_path(&PathBuf::from(path)))
}

fn make_graph_with_file(path: &str) -> (ImportGraph, Interner, FileId) {
    let mut interner = Interner::new();
    let file_id = make_file_id(&mut interner, path);
    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new(path),
        is_test_file: false,
        is_barrel: false,
    });
    (graph, interner, file_id)
}

#[test]
fn external_edge_add_external_node() {
    let mut graph = ImportGraph::new();
    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    assert_eq!(graph.external_node_count(), 1);
}

#[test]
fn external_edge_add_multiple_external_nodes() {
    let mut graph = ImportGraph::new();
    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    graph.add_external_node(ExternalNode {
        name: "react".to_string(),
    });
    assert_eq!(graph.external_node_count(), 2);
}

#[test]
fn external_edge_file_to_external() {
    // A source file can import an external package.
    let (mut graph, interner, file_id) = make_graph_with_file("src/api.ts");
    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    graph.add_file_to_external_edge(file_id, "lodash");

    let importers = graph.files_importing_external("lodash");
    assert_eq!(importers.len(), 1);
    assert_eq!(importers[0], file_id);
    drop(interner); // Used only to produce FileId
}

#[test]
fn external_edge_files_importing_external_empty_for_unknown() {
    let graph = ImportGraph::new();
    let importers = graph.files_importing_external("nonexistent");
    assert!(importers.is_empty());
}

#[test]
fn external_edge_multiple_files_import_same_package() {
    let mut interner = Interner::new();
    let id1 = make_file_id(&mut interner, "src/a.ts");
    let id2 = make_file_id(&mut interner, "src/b.ts");

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: id1,
        path: RootRelativePath::new("src/a.ts"),
        is_test_file: false,
        is_barrel: false,
    });
    graph.add_node(FileNode {
        file_id: id2,
        path: RootRelativePath::new("src/b.ts"),
        is_test_file: false,
        is_barrel: false,
    });
    graph.add_external_node(ExternalNode {
        name: "react".to_string(),
    });
    graph.add_file_to_external_edge(id1, "react");
    graph.add_file_to_external_edge(id2, "react");

    let importers = graph.files_importing_external("react");
    assert_eq!(importers.len(), 2);
}

#[test]
fn external_edge_external_to_external() {
    // External packages can depend on other external packages.
    let mut graph = ImportGraph::new();
    graph.add_external_node(ExternalNode {
        name: "react-dom".to_string(),
    });
    graph.add_external_node(ExternalNode {
        name: "react".to_string(),
    });
    graph.add_external_to_external_edge("react-dom", "react");

    let deps = graph.externals_depending_on("react");
    assert_eq!(deps.len(), 1);
    assert_eq!(deps[0], "react-dom");
}

#[test]
fn external_edge_externals_depending_on_empty_for_unknown() {
    let graph = ImportGraph::new();
    let deps = graph.externals_depending_on("nonexistent");
    assert!(deps.is_empty());
}

#[test]
fn external_edge_existing_file_edges_unaffected() {
    // Adding external edges must not break existing file-to-file edges.
    let mut interner = Interner::new();
    let id_a = make_file_id(&mut interner, "src/a.ts");
    let id_b = make_file_id(&mut interner, "src/b.ts");

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: id_a,
        path: RootRelativePath::new("src/a.ts"),
        is_test_file: false,
        is_barrel: false,
    });
    graph.add_node(FileNode {
        file_id: id_b,
        path: RootRelativePath::new("src/b.ts"),
        is_test_file: false,
        is_barrel: false,
    });
    graph.add_edge(FileEdge {
        from: id_a,
        to: id_b,
        symbols: vec![],
        is_type_only: false,
        kind: EdgeKind::Resolved,
    });
    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    graph.add_file_to_external_edge(id_a, "lodash");

    // File edges still work.
    assert_eq!(graph.imports(id_a).len(), 1);
    assert_eq!(graph.imported_by(id_b).len(), 1);

    // External edges work too.
    let importers = graph.files_importing_external("lodash");
    assert_eq!(importers.len(), 1);
}
