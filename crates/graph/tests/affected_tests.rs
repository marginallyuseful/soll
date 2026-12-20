use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{FileId, Interner};
use soll_graph::affected::AffectedSet;
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_graph::SelectionTask;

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
        symbol_flow: None,
        is_type_only: false,
        kind: EdgeKind::Resolved,
        raw_specifier: None,
    });
}

#[test]
fn affected_set_empty_changed_set() {
    let graph = ImportGraph::new();
    let affected = AffectedSet::compute(&[], &graph, SelectionTask::default());

    assert!(affected.all_files().is_empty());
}

#[test]
fn affected_set_single_changed_file_no_dependents() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts");

    let affected = AffectedSet::compute(&[a], &graph, SelectionTask::default());

    assert!(affected.is_affected(a));
    assert_eq!(affected.all_files().len(), 1);
}

#[test]
fn affected_set_direct_dependent() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let lib = add_node(&mut graph, &mut interner, "lib.ts");
    let app = add_node(&mut graph, &mut interner, "app.ts");

    // app imports lib
    add_edge(&mut graph, app, lib);

    let affected = AffectedSet::compute(&[lib], &graph, SelectionTask::default());

    assert!(affected.is_affected(lib));
    assert!(affected.is_affected(app));
    assert_eq!(affected.all_files().len(), 2);
}

#[test]
fn affected_set_transitive_closure() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let shared = add_node(&mut graph, &mut interner, "shared.ts");
    let mid = add_node(&mut graph, &mut interner, "mid.ts");
    let top = add_node(&mut graph, &mut interner, "top.ts");

    // top → mid → shared
    add_edge(&mut graph, top, mid);
    add_edge(&mut graph, mid, shared);

    let affected = AffectedSet::compute(&[shared], &graph, SelectionTask::default());

    assert!(affected.is_affected(shared));
    assert!(affected.is_affected(mid));
    assert!(affected.is_affected(top));
    assert_eq!(affected.all_files().len(), 3);
}

#[test]
fn affected_set_diamond_dependency() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let shared = add_node(&mut graph, &mut interner, "shared.ts");
    let a = add_node(&mut graph, &mut interner, "a.ts");
    let b = add_node(&mut graph, &mut interner, "b.ts");
    let main = add_node(&mut graph, &mut interner, "main.ts");

    // main → a → shared, main → b → shared
    add_edge(&mut graph, main, a);
    add_edge(&mut graph, main, b);
    add_edge(&mut graph, a, shared);
    add_edge(&mut graph, b, shared);

    let affected = AffectedSet::compute(&[shared], &graph, SelectionTask::default());

    assert_eq!(affected.all_files().len(), 4);
    assert!(affected.is_affected(shared));
    assert!(affected.is_affected(a));
    assert!(affected.is_affected(b));
    assert!(affected.is_affected(main));
}

#[test]
fn affected_set_disconnected_not_affected() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts");
    let b = add_node(&mut graph, &mut interner, "b.ts");
    let c = add_node(&mut graph, &mut interner, "c.ts");

    // b → a, c is disconnected
    add_edge(&mut graph, b, a);

    let affected = AffectedSet::compute(&[a], &graph, SelectionTask::default());

    assert!(affected.is_affected(a));
    assert!(affected.is_affected(b));
    assert!(!affected.is_affected(c));
}

#[test]
fn affected_set_multiple_changed_files() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts");
    let b = add_node(&mut graph, &mut interner, "b.ts");
    let consumer_a = add_node(&mut graph, &mut interner, "consumer_a.ts");
    let consumer_b = add_node(&mut graph, &mut interner, "consumer_b.ts");

    add_edge(&mut graph, consumer_a, a);
    add_edge(&mut graph, consumer_b, b);

    let affected = AffectedSet::compute(&[a, b], &graph, SelectionTask::default());

    assert_eq!(affected.all_files().len(), 4);
}

#[test]
fn affected_set_changed_file_not_in_graph() {
    let graph = ImportGraph::new();
    let mut interner = Interner::new();
    let unknown = FileId::new(interner.intern("unknown.ts"));

    let affected = AffectedSet::compute(&[unknown], &graph, SelectionTask::default());

    // The changed file itself is still in the affected set
    assert!(affected.is_affected(unknown));
    assert_eq!(affected.all_files().len(), 1);
}

#[test]
fn affected_set_shared_lib_many_consumers() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let logger = add_node(&mut graph, &mut interner, "libs/logger/src/index.ts");

    let mut apps = Vec::new();
    for i in 0..10 {
        let app = add_node(
            &mut graph,
            &mut interner,
            &format!("apps/app{}/src/index.ts", i),
        );
        add_edge(&mut graph, app, logger);
        apps.push(app);
    }

    let affected = AffectedSet::compute(&[logger], &graph, SelectionTask::default());

    // logger + 10 apps = 11
    assert_eq!(affected.all_files().len(), 11);
    for app in &apps {
        assert!(affected.is_affected(*app));
    }
}
