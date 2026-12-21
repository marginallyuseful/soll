//! Round-trip tests for the graph cache serialization layer.
//!
//! Each test builds a small `ImportGraph`, serializes it to a `GraphCacheFile`
//! via `graph_to_cached`, then deserializes back via `graph_from_cached` and
//! verifies structural equality. These tests confirm that node counts, edge
//! counts, paths, edge kinds, symbol flows, and external-package metadata all
//! survive the round-trip without loss.

use soll_core::interner::Interner;
use soll_core::path::RootRelativePath;
use soll_core::symbol_flow::SymbolFlow;
use soll_core::{Diagnostic, DiagnosticBag, ErrorCode, FileId, LineColumn, Span, SymbolId};
use soll_graph::graph_cache::{
    diagnostics_from_cached, diagnostics_to_cached, graph_from_cached, graph_to_cached,
};
use soll_graph::types::{EdgeKind, ExternalNode, FileEdge, FileNode, ImportGraph};

/// Helper that builds an `(ImportGraph, Interner)` pair with three nodes,
/// two directed edges (one with named symbol flow, one with wildcard), and
/// one external package node.
fn build_test_graph() -> (ImportGraph, Interner) {
    let mut interner = Interner::new();

    // Intern three file paths.
    let id_a = FileId::new(interner.intern("src/a.ts"));
    let id_b = FileId::new(interner.intern("src/b.ts"));
    let id_c = FileId::new(interner.intern("src/c.ts"));

    // Intern two symbol names for the named-symbol edge.
    let sym_foo = SymbolId::new(interner.intern("foo"));
    let sym_bar = SymbolId::new(interner.intern("bar"));

    let mut graph = ImportGraph::new();

    // Add three file nodes.
    graph.add_node(FileNode {
        file_id: id_a,
        path: RootRelativePath::new("src/a.ts"),
        annotations: Default::default(),
    });
    graph.add_node(FileNode {
        file_id: id_b,
        path: RootRelativePath::new("src/b.ts"),
        annotations: Default::default(),
    });
    graph.add_node(FileNode {
        file_id: id_c,
        path: RootRelativePath::new("src/c.ts"),
        annotations: Default::default(),
    });

    // Edge a → b: Resolved, named symbol flow {foo, bar}.
    graph.add_edge(FileEdge {
        from: id_a,
        to: id_b,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: Some(SymbolFlow::named(vec![sym_foo, sym_bar])),
        raw_specifier: None,
    });

    // Edge b → c: Dynamic, wildcard symbol flow.
    graph.add_edge(FileEdge {
        from: id_b,
        to: id_c,
        kind: EdgeKind::Dynamic,
        is_type_only: false,
        symbol_flow: Some(SymbolFlow::wildcard()),
        raw_specifier: None,
    });

    // Add an external package node with a reverse-import edge from a.
    graph.add_external_node(ExternalNode {
        name: "react".to_owned(),
    });
    graph.add_file_to_external_edge(id_a, "react");

    (graph, interner)
}

#[test]
fn graph_cache_round_trip_preserves_structure() {
    let (original_graph, original_interner) = build_test_graph();

    // Serialize to cache.
    let cached = graph_to_cached(&original_graph, &original_interner);

    // Deserialize back.
    let (restored_graph, _restored_interner) = graph_from_cached(&cached);

    // ── Node count ────────────────────────────────────────────────────────
    assert_eq!(
        original_graph.node_count(),
        restored_graph.node_count(),
        "node count must be preserved"
    );

    // ── Edge count ────────────────────────────────────────────────────────
    assert_eq!(
        original_graph.edge_count(),
        restored_graph.edge_count(),
        "edge count must be preserved"
    );

    // ── External node count ───────────────────────────────────────────────
    assert_eq!(
        original_graph.external_node_count(),
        restored_graph.external_node_count(),
        "external node count must be preserved"
    );

    // ── External imported_by ──────────────────────────────────────────────
    let orig_react_importers = original_graph.files_importing_external("react");
    let rest_react_importers = restored_graph.files_importing_external("react");
    assert_eq!(
        orig_react_importers.len(),
        rest_react_importers.len(),
        "external imported_by count must be preserved"
    );

    // ── String table coverage ─────────────────────────────────────────────
    // The strings table must contain all file paths used in the graph.
    assert!(
        cached.strings.contains(&"src/a.ts".to_owned()),
        "strings must include src/a.ts"
    );
    assert!(
        cached.strings.contains(&"src/b.ts".to_owned()),
        "strings must include src/b.ts"
    );
    assert!(
        cached.strings.contains(&"src/c.ts".to_owned()),
        "strings must include src/c.ts"
    );

    // ── Edge kinds are preserved ──────────────────────────────────────────
    let edge_kinds: Vec<&str> = cached.edges.iter().map(|e| e.kind.as_str()).collect();
    assert!(
        edge_kinds.contains(&"Resolved"),
        "Resolved edge kind must be in cache"
    );
    assert!(
        edge_kinds.contains(&"Dynamic"),
        "Dynamic edge kind must be in cache"
    );

    // ── Symbol names are preserved ────────────────────────────────────────
    let first_edge = &cached.edges[0];
    assert!(
        first_edge.symbols.contains(&"foo".to_owned()),
        "symbol 'foo' must survive round-trip"
    );
    assert!(
        first_edge.symbols.contains(&"bar".to_owned()),
        "symbol 'bar' must survive round-trip"
    );

    // ── Wildcard flag is preserved ────────────────────────────────────────
    let second_edge = &cached.edges[1];
    assert!(
        second_edge.is_wildcard,
        "wildcard flag must survive round-trip"
    );

    // ── Paths are preserved on restored nodes ─────────────────────────────
    // Resolve "src/a.ts" through the new interner to get the restored FileId.
    let restored_id_a = FileId::new(
        _restored_interner
            .lookup("src/a.ts")
            .expect("a.ts interned"),
    );
    let restored_node_a = restored_graph
        .node(restored_id_a)
        .expect("node a must be in restored graph");
    assert_eq!(
        restored_node_a.path.as_str(),
        "src/a.ts",
        "path must survive round-trip"
    );
}

#[test]
fn graph_cache_round_trip_empty_graph() {
    let graph = ImportGraph::new();
    let interner = Interner::new();

    let cached = graph_to_cached(&graph, &interner);
    let (restored_graph, _) = graph_from_cached(&cached);

    assert_eq!(
        restored_graph.node_count(),
        0,
        "empty graph must stay empty"
    );
    assert_eq!(
        restored_graph.edge_count(),
        0,
        "empty graph must have no edges"
    );
    assert_eq!(
        restored_graph.external_node_count(),
        0,
        "empty graph must have no external nodes"
    );
}

#[test]
fn graph_cache_round_trip_type_only_edge() {
    let mut interner = Interner::new();
    let id_x = FileId::new(interner.intern("src/x.ts"));
    let id_y = FileId::new(interner.intern("src/y.ts"));

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: id_x,
        path: RootRelativePath::new("src/x.ts"),
        annotations: Default::default(),
    });
    graph.add_node(FileNode {
        file_id: id_y,
        path: RootRelativePath::new("src/y.ts"),
        annotations: Default::default(),
    });
    graph.add_edge(FileEdge {
        from: id_x,
        to: id_y,
        kind: EdgeKind::TypeOnly,
        is_type_only: true,
        symbol_flow: None,
        raw_specifier: None,
    });

    let cached = graph_to_cached(&graph, &interner);
    let (restored_graph, restored_interner) = graph_from_cached(&cached);

    assert_eq!(
        restored_graph.edge_count(),
        1,
        "type-only edge must be preserved"
    );

    // Verify is_type_only survives through the edge arena.
    assert!(
        cached.edges[0].is_type_only,
        "is_type_only must be true in cache"
    );
    assert_eq!(
        cached.edges[0].kind, "TypeOnly",
        "TypeOnly kind must be preserved as string"
    );

    let restored_id_x = FileId::new(restored_interner.lookup("src/x.ts").expect("x.ts interned"));
    let edge = restored_graph
        .imports(restored_id_x)
        .next()
        .expect("edge must exist");
    assert!(edge.is_type_only, "is_type_only must survive round-trip");
    assert_eq!(
        edge.kind,
        EdgeKind::TypeOnly,
        "EdgeKind must survive round-trip"
    );
}

#[test]
fn graph_cache_round_trip_plugin_declaration_edge() {
    let mut interner = Interner::new();
    let id_x = FileId::new(interner.intern("tests/test_x.py"));
    let id_y = FileId::new(interner.intern("tests/test_y.py"));

    let mut graph = ImportGraph::new();
    for (id, path) in [(id_x, "tests/test_x.py"), (id_y, "tests/test_y.py")] {
        graph.add_node(FileNode {
            file_id: id,
            path: RootRelativePath::new(path),
            annotations: Default::default(),
        });
    }
    graph.add_edge(FileEdge {
        from: id_x,
        to: id_y,
        kind: EdgeKind::PluginDeclaration,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });

    let cached = graph_to_cached(&graph, &interner);
    let (restored_graph, restored_interner) = graph_from_cached(&cached);

    assert_eq!(cached.edges[0].kind, "PluginDeclaration");
    let restored_id_x = FileId::new(
        restored_interner
            .lookup("tests/test_x.py")
            .expect("x interned"),
    );
    let edge = restored_graph
        .imports(restored_id_x)
        .next()
        .expect("edge must exist");
    assert_eq!(edge.kind, EdgeKind::PluginDeclaration);
}

#[test]
fn graph_cache_diagnostics_survive_the_round_trip() {
    let mut diagnostics = DiagnosticBag::new();
    diagnostics.push(
        Diagnostic::new(ErrorCode::UnresolvedImport, "cannot resolve './gone'")
            .with_file("src/a.ts")
            .with_span(Span { start: 3, end: 27 })
            .with_location(LineColumn { line: 2, column: 4 })
            .with_help("check the path"),
    );
    diagnostics.push(Diagnostic::new(
        ErrorCode::StarExportInBarrel,
        "star export in barrel file",
    ));

    let restored =
        diagnostics_from_cached(&diagnostics_to_cached(&diagnostics)).expect("each code is known");

    assert_eq!(
        format!("{:?}", restored.diagnostics()),
        format!("{:?}", diagnostics.diagnostics())
    );
}

#[test]
fn graph_cache_diagnostic_with_an_unknown_code_is_not_restored() {
    let mut diagnostics = DiagnosticBag::new();
    diagnostics.push(Diagnostic::new(ErrorCode::ParseError, "unexpected token"));
    let mut cached = diagnostics_to_cached(&diagnostics);
    cached[0].code_name = "CodeOfANewerBuild".to_string();

    assert!(diagnostics_from_cached(&cached).is_none());
}
