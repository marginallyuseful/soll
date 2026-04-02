use filescope_core::path::RootRelativePath;
use filescope_core::{FileId, Interner};
use filescope_graph::affected::AffectedSet;
use filescope_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

/// Helper: intern a path and create a FileNode.
fn add_node(graph: &mut ImportGraph, interner: &mut Interner, path: &str, is_test: bool) -> FileId {
    let file_id = FileId::new(interner.intern(path));
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new(path),
        is_test_file: is_test,
        is_barrel: false,
    });
    file_id
}

/// Helper: add a directed edge between two files.
fn add_edge(graph: &mut ImportGraph, from: FileId, to: FileId) {
    graph.add_edge(FileEdge {
        from,
        to,
        symbols: vec![],
        is_type_only: false,
        kind: EdgeKind::Resolved,
    });
}

#[test]
fn affected_set_empty_changed_set() {
    let graph = ImportGraph::new();
    let affected = AffectedSet::compute(&[], &graph);

    assert!(affected.all_files().is_empty());
    assert!(affected.test_files().is_empty());
}

#[test]
fn affected_set_single_changed_file_no_dependents() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts", false);

    let affected = AffectedSet::compute(&[a], &graph);

    assert!(affected.is_affected(a));
    assert_eq!(affected.all_files().len(), 1);
}

#[test]
fn affected_set_direct_dependent() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let lib = add_node(&mut graph, &mut interner, "lib.ts", false);
    let app = add_node(&mut graph, &mut interner, "app.ts", false);

    // app imports lib
    add_edge(&mut graph, app, lib);

    let affected = AffectedSet::compute(&[lib], &graph);

    assert!(affected.is_affected(lib));
    assert!(affected.is_affected(app));
    assert_eq!(affected.all_files().len(), 2);
}

#[test]
fn affected_set_transitive_closure() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let shared = add_node(&mut graph, &mut interner, "shared.ts", false);
    let mid = add_node(&mut graph, &mut interner, "mid.ts", false);
    let top = add_node(&mut graph, &mut interner, "top.ts", false);

    // top → mid → shared
    add_edge(&mut graph, top, mid);
    add_edge(&mut graph, mid, shared);

    let affected = AffectedSet::compute(&[shared], &graph);

    assert!(affected.is_affected(shared));
    assert!(affected.is_affected(mid));
    assert!(affected.is_affected(top));
    assert_eq!(affected.all_files().len(), 3);
}

#[test]
fn affected_set_diamond_dependency() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let shared = add_node(&mut graph, &mut interner, "shared.ts", false);
    let a = add_node(&mut graph, &mut interner, "a.ts", false);
    let b = add_node(&mut graph, &mut interner, "b.ts", false);
    let main = add_node(&mut graph, &mut interner, "main.ts", false);

    // main → a → shared, main → b → shared
    add_edge(&mut graph, main, a);
    add_edge(&mut graph, main, b);
    add_edge(&mut graph, a, shared);
    add_edge(&mut graph, b, shared);

    let affected = AffectedSet::compute(&[shared], &graph);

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
    let a = add_node(&mut graph, &mut interner, "a.ts", false);
    let b = add_node(&mut graph, &mut interner, "b.ts", false);
    let c = add_node(&mut graph, &mut interner, "c.ts", false);

    // b → a, c is disconnected
    add_edge(&mut graph, b, a);

    let affected = AffectedSet::compute(&[a], &graph);

    assert!(affected.is_affected(a));
    assert!(affected.is_affected(b));
    assert!(!affected.is_affected(c));
}

#[test]
fn affected_set_test_files_filtered() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let lib = add_node(&mut graph, &mut interner, "lib.ts", false);
    let app = add_node(&mut graph, &mut interner, "app.ts", false);
    let test = add_node(&mut graph, &mut interner, "lib.test.ts", true);

    // app → lib, test → lib
    add_edge(&mut graph, app, lib);
    add_edge(&mut graph, test, lib);

    let affected = AffectedSet::compute(&[lib], &graph);

    assert_eq!(affected.all_files().len(), 3);
    assert_eq!(affected.test_files().len(), 1);
    assert!(affected.test_files().contains(&test));
}

#[test]
fn affected_set_multiple_changed_files() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let a = add_node(&mut graph, &mut interner, "a.ts", false);
    let b = add_node(&mut graph, &mut interner, "b.ts", false);
    let consumer_a = add_node(&mut graph, &mut interner, "consumer_a.ts", false);
    let consumer_b = add_node(&mut graph, &mut interner, "consumer_b.ts", false);

    add_edge(&mut graph, consumer_a, a);
    add_edge(&mut graph, consumer_b, b);

    let affected = AffectedSet::compute(&[a, b], &graph);

    assert_eq!(affected.all_files().len(), 4);
}

#[test]
fn affected_set_changed_file_not_in_graph() {
    let graph = ImportGraph::new();
    let mut interner = Interner::new();
    let unknown = FileId::new(interner.intern("unknown.ts"));

    let affected = AffectedSet::compute(&[unknown], &graph);

    // The changed file itself is still in the affected set
    assert!(affected.is_affected(unknown));
    assert_eq!(affected.all_files().len(), 1);
}

#[test]
fn affected_set_only_test_changed() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let test = add_node(&mut graph, &mut interner, "app.test.ts", true);

    let affected = AffectedSet::compute(&[test], &graph);

    assert_eq!(affected.test_files().len(), 1);
    assert!(affected.test_files().contains(&test));
}

#[test]
fn affected_set_shared_lib_many_consumers() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();
    let logger = add_node(&mut graph, &mut interner, "libs/logger/src/index.ts", false);

    let mut apps = Vec::new();
    for i in 0..10 {
        let app = add_node(
            &mut graph,
            &mut interner,
            &format!("apps/app{}/src/index.ts", i),
            false,
        );
        add_edge(&mut graph, app, logger);
        apps.push(app);
    }

    let affected = AffectedSet::compute(&[logger], &graph);

    // logger + 10 apps = 11
    assert_eq!(affected.all_files().len(), 11);
    for app in &apps {
        assert!(affected.is_affected(*app));
    }
}
