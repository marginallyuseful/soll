use filescope_core::{FileId, Interner, SymbolId};
use filescope_graph::{ContentHash, EdgeKind, FileEdge, FileNode, ImportGraph};
use std::path::PathBuf;

/// Helper: create an interner pre-loaded with some file paths and symbols.
fn setup_interner() -> Interner {
    Interner::new()
}

#[test]
fn graph_types_new_graph_is_empty() {
    let graph = ImportGraph::new();
    assert_eq!(graph.node_count(), 0);
    assert_eq!(graph.edge_count(), 0);
}

#[test]
fn graph_types_add_single_node() {
    let mut interner = setup_interner();
    let file_id = FileId::new(interner.intern("src/index.ts"));
    let node = FileNode {
        file_id,
        path: PathBuf::from("src/index.ts"),
        is_test_file: false,
    };

    let mut graph = ImportGraph::new();
    graph.add_node(node);

    assert_eq!(graph.node_count(), 1);
    let retrieved = graph.node(file_id).expect("node should exist");
    assert_eq!(retrieved.file_id, file_id);
    assert_eq!(retrieved.path, PathBuf::from("src/index.ts"));
    assert!(!retrieved.is_test_file);
}

#[test]
fn graph_types_add_test_file_node() {
    let mut interner = setup_interner();
    let file_id = FileId::new(interner.intern("src/__tests__/index.test.ts"));
    let node = FileNode {
        file_id,
        path: PathBuf::from("src/__tests__/index.test.ts"),
        is_test_file: true,
    };

    let mut graph = ImportGraph::new();
    graph.add_node(node);

    let retrieved = graph.node(file_id).unwrap();
    assert!(retrieved.is_test_file);
}

#[test]
fn graph_types_add_edge_creates_forward_and_reverse_indices() {
    let mut interner = setup_interner();
    let from_id = FileId::new(interner.intern("src/app.ts"));
    let to_id = FileId::new(interner.intern("src/utils.ts"));
    let sym_id = SymbolId::new(interner.intern("format"));

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: from_id,
        path: PathBuf::from("src/app.ts"),
        is_test_file: false,
    });
    graph.add_node(FileNode {
        file_id: to_id,
        path: PathBuf::from("src/utils.ts"),
        is_test_file: false,
    });

    let edge = FileEdge {
        from: from_id,
        to: to_id,
        symbols: vec![sym_id],
        is_type_only: false,
        kind: EdgeKind::Resolved,
    };
    graph.add_edge(edge);

    assert_eq!(graph.edge_count(), 1);

    // Forward: app.ts imports utils.ts
    let imports = graph.imports(from_id);
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].from, from_id);
    assert_eq!(imports[0].to, to_id);
    assert_eq!(imports[0].symbols.len(), 1);
    assert_eq!(imports[0].symbols[0], sym_id);
    assert!(!imports[0].is_type_only);

    // Reverse: utils.ts is imported by app.ts
    let importers = graph.imported_by(to_id);
    assert_eq!(importers.len(), 1);
    assert_eq!(importers[0].from, from_id);
    assert_eq!(importers[0].to, to_id);
}

#[test]
fn graph_types_type_only_edge() {
    let mut interner = setup_interner();
    let from_id = FileId::new(interner.intern("src/handler.ts"));
    let to_id = FileId::new(interner.intern("src/types.ts"));
    let sym_id = SymbolId::new(interner.intern("Config"));

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: from_id,
        path: PathBuf::from("src/handler.ts"),
        is_test_file: false,
    });
    graph.add_node(FileNode {
        file_id: to_id,
        path: PathBuf::from("src/types.ts"),
        is_test_file: false,
    });

    graph.add_edge(FileEdge {
        from: from_id,
        to: to_id,
        symbols: vec![sym_id],
        is_type_only: true,
        kind: EdgeKind::Resolved,
    });

    let imports = graph.imports(from_id);
    assert_eq!(imports.len(), 1);
    assert!(imports[0].is_type_only);
}

#[test]
fn graph_types_multiple_edges_from_same_file() {
    let mut interner = setup_interner();
    let from_id = FileId::new(interner.intern("src/main.ts"));
    let to_a = FileId::new(interner.intern("src/a.ts"));
    let to_b = FileId::new(interner.intern("src/b.ts"));

    let mut graph = ImportGraph::new();
    for (id, path) in [
        (from_id, "src/main.ts"),
        (to_a, "src/a.ts"),
        (to_b, "src/b.ts"),
    ] {
        graph.add_node(FileNode {
            file_id: id,
            path: PathBuf::from(path),
            is_test_file: false,
        });
    }

    graph.add_edge(FileEdge {
        from: from_id,
        to: to_a,
        symbols: vec![],
        is_type_only: false,
        kind: EdgeKind::Resolved,
    });
    graph.add_edge(FileEdge {
        from: from_id,
        to: to_b,
        symbols: vec![],
        is_type_only: false,
        kind: EdgeKind::Resolved,
    });

    assert_eq!(graph.edge_count(), 2);
    assert_eq!(graph.imports(from_id).len(), 2);
    assert_eq!(graph.imported_by(to_a).len(), 1);
    assert_eq!(graph.imported_by(to_b).len(), 1);
}

#[test]
fn graph_types_imports_returns_empty_for_unknown_file() {
    let mut interner = setup_interner();
    let unknown_id = FileId::new(interner.intern("nonexistent.ts"));
    let graph = ImportGraph::new();

    assert!(graph.imports(unknown_id).is_empty());
    assert!(graph.imported_by(unknown_id).is_empty());
}

#[test]
fn graph_types_node_returns_none_for_unknown_file() {
    let mut interner = setup_interner();
    let unknown_id = FileId::new(interner.intern("nonexistent.ts"));
    let graph = ImportGraph::new();

    assert!(graph.node(unknown_id).is_none());
}

#[test]
fn graph_types_nodes_iterator() {
    let mut interner = setup_interner();
    let id_a = FileId::new(interner.intern("a.ts"));
    let id_b = FileId::new(interner.intern("b.ts"));

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: id_a,
        path: PathBuf::from("a.ts"),
        is_test_file: false,
    });
    graph.add_node(FileNode {
        file_id: id_b,
        path: PathBuf::from("b.ts"),
        is_test_file: true,
    });

    let nodes: Vec<_> = graph.nodes().collect();
    assert_eq!(nodes.len(), 2);
}

#[test]
fn graph_types_content_hash_from_bytes() {
    let data = b"hello world";
    let hash = ContentHash::from_bytes(data);

    // xxHash3-64 produces 8 bytes
    assert_eq!(hash.0.len(), 8);
    // Deterministic: same input produces same hash
    let hash2 = ContentHash::from_bytes(data);
    assert_eq!(hash.0, hash2.0);
}

#[test]
fn graph_types_content_hash_different_inputs_differ() {
    let hash_a = ContentHash::from_bytes(b"file content A");
    let hash_b = ContentHash::from_bytes(b"file content B");

    assert_ne!(hash_a.0, hash_b.0);
}

#[test]
fn graph_types_content_hash_empty_input() {
    let hash = ContentHash::from_bytes(b"");
    // xxHash3-64 produces 8 bytes
    assert_eq!(hash.0.len(), 8);
    // Ensure it's not all zeros (i.e., the hash was actually computed)
    assert_ne!(hash.0, [0u8; 8]);
}

#[test]
fn graph_types_edge_with_multiple_symbols() {
    let mut interner = setup_interner();
    let from_id = FileId::new(interner.intern("src/consumer.ts"));
    let to_id = FileId::new(interner.intern("src/lib.ts"));
    let sym_a = SymbolId::new(interner.intern("foo"));
    let sym_b = SymbolId::new(interner.intern("bar"));
    let sym_c = SymbolId::new(interner.intern("baz"));

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: from_id,
        path: PathBuf::from("src/consumer.ts"),
        is_test_file: false,
    });
    graph.add_node(FileNode {
        file_id: to_id,
        path: PathBuf::from("src/lib.ts"),
        is_test_file: false,
    });

    graph.add_edge(FileEdge {
        from: from_id,
        to: to_id,
        symbols: vec![sym_a, sym_b, sym_c],
        is_type_only: false,
        kind: EdgeKind::Resolved,
    });

    let imports = graph.imports(from_id);
    assert_eq!(imports[0].symbols.len(), 3);
}

#[test]
fn graph_types_default_trait() {
    // ImportGraph implements Default
    let graph = ImportGraph::default();
    assert_eq!(graph.node_count(), 0);
    assert_eq!(graph.edge_count(), 0);
}
