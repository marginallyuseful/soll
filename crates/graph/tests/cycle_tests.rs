use filescope_core::annotations::Annotations;
use filescope_core::path::RootRelativePath;
use filescope_core::{FileId, Interner};
use filescope_graph::cycles::{cycles_to_diagnostics, detect_cycles};
use filescope_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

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

/// Helper: add a directed edge between two files.
fn add_edge(graph: &mut ImportGraph, from: FileId, to: FileId) {
    graph.add_edge(FileEdge {
        from,
        to,
        annotations: Annotations::new(),
        is_type_only: false,
        kind: EdgeKind::Resolved,
    });
}

#[test]
fn cycle_empty_graph_has_no_cycles() {
    let graph = ImportGraph::new();
    let cycles = detect_cycles(&graph);
    assert!(cycles.is_empty());
}

#[test]
fn cycle_single_node_no_edges_no_cycles() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    add_node(&mut graph, &mut interner, "a.ts");

    let cycles = detect_cycles(&graph);
    assert!(cycles.is_empty());
}

#[test]
fn cycle_linear_chain_no_cycles() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts");
    let b = add_node(&mut graph, &mut interner, "b.ts");
    let c = add_node(&mut graph, &mut interner, "c.ts");

    add_edge(&mut graph, a, b);
    add_edge(&mut graph, b, c);

    let cycles = detect_cycles(&graph);
    assert!(cycles.is_empty());
}

#[test]
fn cycle_simple_two_node_cycle() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts");
    let b = add_node(&mut graph, &mut interner, "b.ts");

    add_edge(&mut graph, a, b);
    add_edge(&mut graph, b, a);

    let cycles = detect_cycles(&graph);
    assert_eq!(cycles.len(), 1);
    assert!(cycles[0].path.len() >= 2);
    // The cycle should contain both a and b
    assert!(cycles[0].path.contains(&a));
    assert!(cycles[0].path.contains(&b));
}

#[test]
fn cycle_three_node_cycle() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts");
    let b = add_node(&mut graph, &mut interner, "b.ts");
    let c = add_node(&mut graph, &mut interner, "c.ts");

    add_edge(&mut graph, a, b);
    add_edge(&mut graph, b, c);
    add_edge(&mut graph, c, a);

    let cycles = detect_cycles(&graph);
    assert_eq!(cycles.len(), 1);
    assert_eq!(cycles[0].path.len(), 3);
}

#[test]
fn cycle_self_loop() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts");

    add_edge(&mut graph, a, a);

    let cycles = detect_cycles(&graph);
    assert_eq!(cycles.len(), 1);
    assert_eq!(cycles[0].path.len(), 1);
    assert_eq!(cycles[0].path[0], a);
}

#[test]
fn cycle_diamond_no_cycle() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let main = add_node(&mut graph, &mut interner, "main.ts");
    let a = add_node(&mut graph, &mut interner, "a.ts");
    let b = add_node(&mut graph, &mut interner, "b.ts");
    let shared = add_node(&mut graph, &mut interner, "shared.ts");

    add_edge(&mut graph, main, a);
    add_edge(&mut graph, main, b);
    add_edge(&mut graph, a, shared);
    add_edge(&mut graph, b, shared);

    let cycles = detect_cycles(&graph);
    assert!(cycles.is_empty());
}

#[test]
fn cycle_to_diagnostics_produces_messages() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "src/a.ts");
    let b = add_node(&mut graph, &mut interner, "src/b.ts");

    add_edge(&mut graph, a, b);
    add_edge(&mut graph, b, a);

    let cycles = detect_cycles(&graph);
    let diags = cycles_to_diagnostics(&cycles, &interner);

    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].code, filescope_core::ErrorCode::CycleDetected);
    let msg = &diags[0].message;
    assert!(msg.contains("src/a.ts") || msg.contains("src/b.ts"));
}

#[test]
fn cycle_mixed_cycle_and_acyclic() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts");
    let b = add_node(&mut graph, &mut interner, "b.ts");
    let c = add_node(&mut graph, &mut interner, "c.ts");
    let d = add_node(&mut graph, &mut interner, "d.ts");

    // a → b → c → b (cycle in b-c), d → a (no cycle for d)
    add_edge(&mut graph, a, b);
    add_edge(&mut graph, b, c);
    add_edge(&mut graph, c, b);
    add_edge(&mut graph, d, a);

    let cycles = detect_cycles(&graph);
    assert_eq!(cycles.len(), 1);
    assert!(cycles[0].path.contains(&b));
    assert!(cycles[0].path.contains(&c));
}

#[test]
fn cycle_two_separate_cycles() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts");
    let b = add_node(&mut graph, &mut interner, "b.ts");
    let c = add_node(&mut graph, &mut interner, "c.ts");
    let d = add_node(&mut graph, &mut interner, "d.ts");

    // Cycle 1: a ↔ b
    add_edge(&mut graph, a, b);
    add_edge(&mut graph, b, a);

    // Cycle 2: c ↔ d
    add_edge(&mut graph, c, d);
    add_edge(&mut graph, d, c);

    let cycles = detect_cycles(&graph);
    assert_eq!(cycles.len(), 2);
}
