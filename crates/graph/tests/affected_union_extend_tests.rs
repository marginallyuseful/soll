//! Tests for `AffectedSet::union_extend` — merging extra file ids into an
//! already-computed affected set (used by the F-1 conservative-deopt path
//! to over-select a manifest's package/workspace scope without dropping the
//! BFS-derived result).

use std::path::PathBuf;

use soll_core::annotations::Annotations;
use soll_core::ids::FileId;
use soll_core::interner::{Interner, InternerExt};
use soll_core::path::RootRelativePath;
use soll_graph::affected::AffectedSet;
use soll_graph::types::{FileNode, ImportGraph};

fn add_file(graph: &mut ImportGraph, interner: &mut Interner, path: &str) -> FileId {
    let id = FileId::new(interner.intern_path(&PathBuf::from(path)));
    graph.add_node(FileNode {
        file_id: id,
        path: RootRelativePath::new(path),
        annotations: Annotations::new(),
    });
    id
}

#[test]
fn union_extend_adds_extra_files_to_an_existing_affected_set() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_a = add_file(&mut graph, &mut interner, "src/a.ts");
    let id_b = add_file(&mut graph, &mut interner, "src/b.ts");

    let mut affected = AffectedSet::compute(&[id_a], &graph);
    assert!(!affected.is_affected(id_b));

    affected.union_extend([id_b]);

    assert!(affected.is_affected(id_a));
    assert!(affected.is_affected(id_b));
}

#[test]
fn apply_deopts_workspace_scope_covers_all_files() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_a = add_file(&mut graph, &mut interner, "packages/foo/index.ts");
    let id_b = add_file(&mut graph, &mut interner, "packages/bar/index.ts");

    let mut affected = AffectedSet::compute(&[], &graph);
    let deopts = vec![soll_lockfile::manifest::Deopt {
        reason: "no base pre-image available".to_string(),
        path: "pnpm-lock.yaml".to_string(),
        scope: soll_lockfile::manifest::DeoptScope::Workspace,
        precise: false,
    }];

    affected.apply_deopts(&graph, &deopts);

    assert!(affected.is_affected(id_a));
    assert!(affected.is_affected(id_b));
}

#[test]
fn apply_deopts_package_scope_only_covers_that_package() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_foo = add_file(&mut graph, &mut interner, "packages/foo/index.ts");
    let id_bar = add_file(&mut graph, &mut interner, "packages/bar/index.ts");

    let mut affected = AffectedSet::compute(&[], &graph);
    let deopts = vec![soll_lockfile::manifest::Deopt {
        reason: "precise diffing not supported for this manifest kind".to_string(),
        path: "packages/foo/package.json".to_string(),
        scope: soll_lockfile::manifest::DeoptScope::Package("packages/foo".to_string()),
        precise: false,
    }];

    affected.apply_deopts(&graph, &deopts);

    assert!(affected.is_affected(id_foo));
    assert!(!affected.is_affected(id_bar));
}

#[test]
fn apply_deopts_package_scope_propagates_to_external_importers() {
    use soll_graph::types::{EdgeKind, FileEdge};

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_foo = add_file(&mut graph, &mut interner, "packages/foo/index.ts");
    let id_bar = add_file(&mut graph, &mut interner, "packages/bar/consumer.ts");

    // bar imports foo — bar is an external importer of foo.
    graph.add_edge(FileEdge {
        from: id_bar,
        to: id_foo,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });

    let mut affected = AffectedSet::compute(&[], &graph);
    let deopts = vec![soll_lockfile::manifest::Deopt {
        reason: "package.json change affects runtime behavior".to_string(),
        path: "packages/foo/package.json".to_string(),
        scope: soll_lockfile::manifest::DeoptScope::Package("packages/foo".to_string()),
        precise: false,
    }];

    affected.apply_deopts(&graph, &deopts);

    assert!(
        affected.is_affected(id_foo),
        "foo must be affected by its own package.json deopt"
    );
    assert!(
        affected.is_affected(id_bar),
        "bar imports foo, so a package.json change in foo must propagate to bar (F-1 soundness)"
    );
}
