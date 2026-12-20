use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
use soll_core::path::RootRelativePath;
use soll_core::symbol_flow::SymbolFlow;
use soll_core::{FileId, Interner, SymbolId};
use soll_graph::{EdgeKind, FileEdge, FileNode, ImportGraph};

/// Helper: create an interner pre-loaded with some file paths and symbols.
fn setup_interner() -> Interner {
    Interner::new()
}

/// Helper: create a FileEdge with an inline SymbolFlow.
fn make_edge(
    from: FileId,
    to: FileId,
    symbols: Vec<SymbolId>,
    is_type_only: bool,
    kind: EdgeKind,
) -> FileEdge {
    let symbol_flow = if symbols.is_empty() {
        None
    } else {
        Some(SymbolFlow::named(symbols))
    };
    FileEdge {
        from,
        to,
        kind,
        is_type_only,
        symbol_flow,
        raw_specifier: None,
    }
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
        path: RootRelativePath::new("src/index.ts"),
        annotations: Annotations::new(),
    };

    let mut graph = ImportGraph::new();
    graph.add_node(node);

    assert_eq!(graph.node_count(), 1);
    let retrieved = graph.node(file_id).expect("node should exist");
    assert_eq!(retrieved.file_id, file_id);
    assert_eq!(retrieved.path, RootRelativePath::new("src/index.ts"));
    assert!(retrieved.annotations.is_empty());
}

#[test]
fn graph_types_add_node_with_annotations() {
    let mut interner = setup_interner();
    let file_id = FileId::new(interner.intern("src/index.ts"));
    const TEST_U32: AnnotationKey<u32> = AnnotationKey::new("test", TypeTag::U32);
    let mut annotations = Annotations::new();
    annotations.set(&TEST_U32, &42u32);
    let node = FileNode {
        file_id,
        path: RootRelativePath::new("src/index.ts"),
        annotations,
    };

    let mut graph = ImportGraph::new();
    graph.add_node(node);

    let retrieved = graph.node(file_id).unwrap();
    assert_eq!(retrieved.annotations.get(&TEST_U32), Some(42));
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
        path: RootRelativePath::new("src/app.ts"),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: to_id,
        path: RootRelativePath::new("src/utils.ts"),
        annotations: Annotations::new(),
    });

    graph.add_edge(make_edge(
        from_id,
        to_id,
        vec![sym_id],
        false,
        EdgeKind::Resolved,
    ));

    assert_eq!(graph.edge_count(), 1);

    // Forward: app.ts imports utils.ts
    let imports: Vec<_> = graph.imports(from_id).collect();
    assert_eq!(imports.len(), 1);
    assert_eq!(imports[0].from, from_id);
    assert_eq!(imports[0].to, to_id);
    let flow = imports[0]
        .symbol_flow
        .as_ref()
        .expect("edge should have symbol flow");
    assert_eq!(flow.names.len(), 1);
    assert_eq!(flow.names[0], sym_id);
    assert!(!imports[0].is_type_only);

    // Reverse: utils.ts is imported by app.ts
    let importers: Vec<_> = graph.imported_by(to_id).collect();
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
        path: RootRelativePath::new("src/handler.ts"),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: to_id,
        path: RootRelativePath::new("src/types.ts"),
        annotations: Annotations::new(),
    });

    graph.add_edge(make_edge(
        from_id,
        to_id,
        vec![sym_id],
        true,
        EdgeKind::Resolved,
    ));

    let imports: Vec<_> = graph.imports(from_id).collect();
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
            path: RootRelativePath::new(path),
            annotations: Annotations::new(),
        });
    }

    graph.add_edge(make_edge(from_id, to_a, vec![], false, EdgeKind::Resolved));
    graph.add_edge(make_edge(from_id, to_b, vec![], false, EdgeKind::Resolved));

    assert_eq!(graph.edge_count(), 2);
    assert_eq!(graph.import_count(from_id), 2);
    assert_eq!(graph.imported_by_count(to_a), 1);
    assert_eq!(graph.imported_by_count(to_b), 1);
}

#[test]
fn graph_types_imports_returns_empty_for_unknown_file() {
    let mut interner = setup_interner();
    let unknown_id = FileId::new(interner.intern("nonexistent.ts"));
    let graph = ImportGraph::new();

    assert!(graph.has_no_imports(unknown_id));
    assert!(graph.imported_by(unknown_id).next().is_none());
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
        path: RootRelativePath::new("a.ts"),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: id_b,
        path: RootRelativePath::new("b.ts"),
        annotations: Annotations::new(),
    });

    let nodes: Vec<_> = graph.nodes_by_path().collect();
    assert_eq!(nodes.len(), 2);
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
        path: RootRelativePath::new("src/consumer.ts"),
        annotations: Annotations::new(),
    });
    graph.add_node(FileNode {
        file_id: to_id,
        path: RootRelativePath::new("src/lib.ts"),
        annotations: Annotations::new(),
    });

    graph.add_edge(make_edge(
        from_id,
        to_id,
        vec![sym_a, sym_b, sym_c],
        false,
        EdgeKind::Resolved,
    ));

    let imports: Vec<_> = graph.imports(from_id).collect();
    let flow = imports[0]
        .symbol_flow
        .as_ref()
        .expect("edge should have symbol flow");
    assert_eq!(flow.names.len(), 3);
}

#[test]
fn graph_types_default_trait() {
    // ImportGraph implements Default
    let graph = ImportGraph::default();
    assert_eq!(graph.node_count(), 0);
    assert_eq!(graph.edge_count(), 0);
}
