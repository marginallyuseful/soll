//! Tests for the explain-aware BFS in `crates/cli/src/explain.rs`.
//!
//! All test names contain `affected_explain` to match the test filter.
//! Graphs are constructed directly (not via FactsPipelineBuilder) so that
//! FileIds and edges are deterministic in tests.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use filescope_core::ids::FileId;
use filescope_core::interner::{Interner, InternerExt};
use filescope_core::path::RootRelativePath;
use filescope_graph::types::{EdgeKind, ExternalNode, FileEdge, FileNode, ImportGraph};

use filescope_cli::explain::{explain_affected, AffectedFileEntry, AffectedReason};
use filescope_core::annotations::Annotations;

/// Helper: intern an absolute path and add a file node to the graph.
///
/// Returns the [`FileId`] for the node. The `abs_path` is used only for interning
/// the `FileId`; the node's `path` field stores the root-relative portion
/// (everything after "/p/") so that `explain_affected` emits correct relative paths.
fn add_file(graph: &mut ImportGraph, interner: &mut Interner, abs_path: &str) -> FileId {
    let id = FileId::new(interner.intern_path(&PathBuf::from(abs_path)));
    // Strip the "/p/" prefix to get the root-relative path stored in FileNode.
    let rel = abs_path.strip_prefix("/p/").unwrap_or(abs_path);
    graph.add_node(FileNode {
        file_id: id,
        path: RootRelativePath::new(rel),
        annotations: Annotations::new(),
    });
    id
}

/// Helper: add a resolved file→file import edge.
fn add_edge(graph: &mut ImportGraph, from: FileId, to: FileId) {
    graph.add_edge(FileEdge {
        from,
        to,
        annotations: Annotations::new(),
        is_type_only: false,
        kind: EdgeKind::Resolved,
    });
}

/// Helper: find AffectedFileEntry by path suffix.
fn find_entry<'a>(
    entries: &'a [AffectedFileEntry],
    path_suffix: &str,
) -> Option<&'a AffectedFileEntry> {
    entries.iter().find(|e| e.path.ends_with(path_suffix))
}

#[test]
fn affected_explain_directly_changed_file_has_changed_reason() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let a_id = add_file(&mut graph, &mut interner, "/p/src/a.ts");

    let root = Path::new("/p");
    let changed = vec![a_id];
    let changed_pkgs = HashSet::new();

    let entries = explain_affected(&changed, &changed_pkgs, &graph, &interner, root, None);

    assert_eq!(entries.len(), 1, "only one file should be affected");
    let entry = find_entry(&entries, "src/a.ts").expect("a.ts entry not found");
    assert_eq!(entry.path, "src/a.ts");
    assert!(
        matches!(entry.reason, AffectedReason::Changed),
        "directly changed file should have Changed reason, got: {:?}",
        entry.reason
    );
}

#[test]
fn affected_explain_one_hop_dependent_has_imports_reason_with_via() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let a_id = add_file(&mut graph, &mut interner, "/p/src/a.ts");
    let b_id = add_file(&mut graph, &mut interner, "/p/src/b.ts");
    // b.ts imports a.ts.
    add_edge(&mut graph, b_id, a_id);

    let root = Path::new("/p");
    let changed = vec![a_id];
    let changed_pkgs = HashSet::new();

    let entries = explain_affected(&changed, &changed_pkgs, &graph, &interner, root, None);

    assert_eq!(entries.len(), 2, "both a.ts and b.ts should be affected");

    // Check a.ts is Changed.
    let a_entry = find_entry(&entries, "src/a.ts").expect("a.ts entry not found");
    assert!(matches!(a_entry.reason, AffectedReason::Changed));

    // Check b.ts is Imports with via = ["src/a.ts"].
    let b_entry = find_entry(&entries, "src/b.ts").expect("b.ts entry not found");
    match &b_entry.reason {
        AffectedReason::Imports { via } => {
            assert_eq!(via.len(), 1, "one-hop should have via length 1");
            assert_eq!(via[0], "src/a.ts", "via should be src/a.ts, got: {:?}", via);
        }
        other => panic!("expected Imports reason for b.ts, got: {:?}", other),
    }
}

#[test]
fn affected_explain_two_hop_dependent_has_full_via_chain() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let a_id = add_file(&mut graph, &mut interner, "/p/src/a.ts");
    let b_id = add_file(&mut graph, &mut interner, "/p/src/b.ts");
    let c_id = add_file(&mut graph, &mut interner, "/p/src/c.ts");
    // b.ts imports a.ts; c.ts imports b.ts.
    add_edge(&mut graph, b_id, a_id);
    add_edge(&mut graph, c_id, b_id);

    let root = Path::new("/p");
    let changed = vec![a_id];
    let changed_pkgs = HashSet::new();

    let entries = explain_affected(&changed, &changed_pkgs, &graph, &interner, root, None);

    assert_eq!(
        entries.len(),
        3,
        "a.ts, b.ts, and c.ts should all be affected"
    );

    // c.ts should have via = ["src/a.ts", "src/b.ts"] (full chain from seed to predecessor).
    let c_entry = find_entry(&entries, "src/c.ts").expect("c.ts entry not found");
    match &c_entry.reason {
        AffectedReason::Imports { via } => {
            assert_eq!(
                via.len(),
                2,
                "two-hop should have via length 2, got: {:?}",
                via
            );
            assert_eq!(
                via[0], "src/a.ts",
                "via[0] should be src/a.ts (the seed), got: {:?}",
                via
            );
            assert_eq!(
                via[1], "src/b.ts",
                "via[1] should be src/b.ts (intermediate), got: {:?}",
                via
            );
        }
        other => panic!("expected Imports reason for c.ts, got: {:?}", other),
    }
}

#[test]
fn affected_explain_package_triggered_file_has_package_reason() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let app_id = add_file(&mut graph, &mut interner, "/p/src/app.ts");
    // Register the external package and wire the reverse edge.
    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    graph.add_file_to_external_edge(app_id, "lodash");

    let root = Path::new("/p");
    let changed_files = vec![];
    let mut changed_pkgs = HashSet::new();
    changed_pkgs.insert("lodash".to_string());

    let entries = explain_affected(&changed_files, &changed_pkgs, &graph, &interner, root, None);

    // app.ts imports lodash which is in the changed packages.
    let app_entry = find_entry(&entries, "src/app.ts");
    assert!(app_entry.is_some(), "app.ts should be in the affected set");
    let app_entry = app_entry.unwrap();
    match &app_entry.reason {
        AffectedReason::Package { via } => {
            assert_eq!(via.len(), 1, "package reason via should have 1 entry");
            assert_eq!(via[0], "lodash", "via should contain the package name");
        }
        other => panic!("expected Package reason for app.ts, got: {:?}", other),
    }
}

#[test]
fn affected_explain_depth_truncates_via_chain() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let a_id = add_file(&mut graph, &mut interner, "/p/src/a.ts");
    let b_id = add_file(&mut graph, &mut interner, "/p/src/b.ts");
    let c_id = add_file(&mut graph, &mut interner, "/p/src/c.ts");
    add_edge(&mut graph, b_id, a_id);
    add_edge(&mut graph, c_id, b_id);

    let root = Path::new("/p");
    let changed = vec![a_id];
    let changed_pkgs = HashSet::new();

    // depth = 1 should truncate via to just the last 1 entry.
    let entries = explain_affected(&changed, &changed_pkgs, &graph, &interner, root, Some(1));

    let c_entry = find_entry(&entries, "src/c.ts").expect("c.ts entry not found");
    match &c_entry.reason {
        AffectedReason::Imports { via } => {
            assert_eq!(
                via.len(),
                1,
                "depth=1 should truncate via to 1 entry, got: {:?}",
                via
            );
            // Last entry should be the closest predecessor (src/b.ts).
            assert_eq!(
                via[0], "src/b.ts",
                "truncated via should contain the closest hop (src/b.ts), got: {:?}",
                via
            );
        }
        other => panic!(
            "expected Imports reason for c.ts after depth truncation, got: {:?}",
            other
        ),
    }
}

#[test]
fn affected_explain_depth_zero_gives_empty_via() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let a_id = add_file(&mut graph, &mut interner, "/p/src/a.ts");
    let b_id = add_file(&mut graph, &mut interner, "/p/src/b.ts");
    add_edge(&mut graph, b_id, a_id);

    let root = Path::new("/p");
    let changed = vec![a_id];
    let changed_pkgs = HashSet::new();

    // depth = 0 should give empty via for all non-Changed entries.
    let entries = explain_affected(&changed, &changed_pkgs, &graph, &interner, root, Some(0));

    let b_entry = find_entry(&entries, "src/b.ts").expect("b.ts entry not found");
    match &b_entry.reason {
        AffectedReason::Imports { via } => {
            assert!(
                via.is_empty(),
                "depth=0 should truncate via to empty, got: {:?}",
                via
            );
        }
        other => panic!("expected Imports reason for b.ts, got: {:?}", other),
    }
}

#[test]
fn affected_explain_empty_changed_set_produces_empty_result() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    add_file(&mut graph, &mut interner, "/p/src/a.ts");

    let root = Path::new("/p");
    let changed = vec![];
    let changed_pkgs = HashSet::new();

    let entries = explain_affected(&changed, &changed_pkgs, &graph, &interner, root, None);

    assert!(
        entries.is_empty(),
        "no changes should produce no affected files"
    );
}
