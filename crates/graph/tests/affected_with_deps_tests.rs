//! Tests for AffectedSet::compute_with_deps — affected set with external package changes.

use soll_core::annotations::Annotations;
use std::collections::HashSet;
use std::path::PathBuf;

use soll_core::ids::FileId;
use soll_core::interner::{Interner, InternerExt};
use soll_core::path::RootRelativePath;
use soll_graph::affected::AffectedSet;
use soll_graph::types::{EdgeKind, ExternalNode, FileEdge, FileNode, ImportGraph};
use soll_graph::SelectionTask;

fn make_file_id(interner: &mut Interner, path: &str) -> FileId {
    FileId::new(interner.intern_path(&PathBuf::from(path)))
}

fn add_file(graph: &mut ImportGraph, interner: &mut Interner, path: &str) -> FileId {
    let id = make_file_id(interner, path);
    graph.add_node(FileNode {
        file_id: id,
        path: RootRelativePath::new(path),
        annotations: Annotations::new(),
    });
    id
}

fn pkg_set(names: &[&str]) -> HashSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

#[test]
fn affected_with_deps_file_only_changes_backward_compat() {
    // compute_with_deps with no changed packages behaves like compute().
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_a = add_file(&mut graph, &mut interner, "src/a.ts");
    let id_b = add_file(&mut graph, &mut interner, "src/b.ts");

    graph.add_edge(FileEdge {
        from: id_b,
        to: id_a,
        symbol_flow: None,
        is_type_only: false,
        kind: EdgeKind::Resolved,
        raw_specifier: None,
    });

    let affected =
        AffectedSet::compute_with_deps(&[id_a], &HashSet::new(), &graph, SelectionTask::default());
    // b imports a → both are affected.
    assert!(affected.is_affected(id_a));
    assert!(affected.is_affected(id_b));
}

#[test]
fn affected_with_deps_package_only_change_finds_importing_files() {
    // When a package changes, all files importing it are affected.
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_a = add_file(&mut graph, &mut interner, "src/a.ts");
    let id_b = add_file(&mut graph, &mut interner, "src/b.ts");

    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    graph.add_file_to_external_edge(id_a, "lodash");
    // b does NOT import lodash.

    let affected = AffectedSet::compute_with_deps(
        &[],
        &pkg_set(&["lodash"]),
        &graph,
        SelectionTask::default(),
    );
    assert!(
        affected.is_affected(id_a),
        "a imports lodash and must be affected"
    );
    assert!(!affected.is_affected(id_b), "b does not import lodash");
}

#[test]
fn affected_with_deps_package_change_propagates_to_importers_of_importers() {
    // If a changes due to package change, b (which imports a) must also be affected.
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_a = add_file(&mut graph, &mut interner, "src/a.ts");
    let id_b = add_file(&mut graph, &mut interner, "src/b.ts");

    graph.add_external_node(ExternalNode {
        name: "react".to_string(),
    });
    graph.add_file_to_external_edge(id_a, "react");

    // b imports a.
    graph.add_edge(FileEdge {
        from: id_b,
        to: id_a,
        symbol_flow: None,
        is_type_only: false,
        kind: EdgeKind::Resolved,
        raw_specifier: None,
    });

    let affected =
        AffectedSet::compute_with_deps(&[], &pkg_set(&["react"]), &graph, SelectionTask::default());
    assert!(affected.is_affected(id_a), "a imports react");
    assert!(
        affected.is_affected(id_b),
        "b imports a which imports react"
    );
}

#[test]
fn affected_with_deps_mixed_file_and_package_changes() {
    // Both changed files and changed packages seed the BFS.
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_a = add_file(&mut graph, &mut interner, "src/a.ts");
    let id_b = add_file(&mut graph, &mut interner, "src/b.ts");
    let id_c = add_file(&mut graph, &mut interner, "src/c.ts");

    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    // c imports lodash.
    graph.add_file_to_external_edge(id_c, "lodash");

    // b imports a.
    graph.add_edge(FileEdge {
        from: id_b,
        to: id_a,
        symbol_flow: None,
        is_type_only: false,
        kind: EdgeKind::Resolved,
        raw_specifier: None,
    });

    // Changed: file a and package lodash.
    let affected = AffectedSet::compute_with_deps(
        &[id_a],
        &pkg_set(&["lodash"]),
        &graph,
        SelectionTask::default(),
    );
    assert!(affected.is_affected(id_a), "a is directly changed");
    assert!(affected.is_affected(id_b), "b imports a");
    assert!(affected.is_affected(id_c), "c imports changed lodash");
}

#[test]
fn affected_with_deps_unknown_package_ignored() {
    // A package in the changed set that has no edges in the graph is silently ignored.
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    let id_a = add_file(&mut graph, &mut interner, "src/a.ts");

    let affected = AffectedSet::compute_with_deps(
        &[],
        &pkg_set(&["unknown-pkg"]),
        &graph,
        SelectionTask::default(),
    );
    assert!(!affected.is_affected(id_a));
}

#[test]
fn affected_with_deps_both_empty_empty_result() {
    let graph = ImportGraph::new();
    let affected =
        AffectedSet::compute_with_deps(&[], &HashSet::new(), &graph, SelectionTask::default());
    assert_eq!(affected.all_files().len(), 0);
}
