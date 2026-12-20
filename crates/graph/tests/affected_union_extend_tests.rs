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
use soll_graph::SelectionTask;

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

    let mut affected = AffectedSet::compute(&[id_a], &graph, SelectionTask::default());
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

    let mut affected = AffectedSet::compute(&[], &graph, SelectionTask::default());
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

    let mut affected = AffectedSet::compute(&[], &graph, SelectionTask::default());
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

    let mut affected = AffectedSet::compute(&[], &graph, SelectionTask::default());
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

fn bazel_package_deopt(dir: &str) -> soll_lockfile::manifest::Deopt {
    soll_lockfile::manifest::Deopt {
        reason: "bazel BUILD file changed".to_string(),
        path: format!("{dir}/BUILD.bazel"),
        scope: soll_lockfile::manifest::DeoptScope::BazelPackage(dir.to_string()),
        precise: false,
    }
}

#[test]
fn apply_deopts_bazel_package_excludes_nested_packages() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_own = add_file(&mut graph, &mut interner, "pkg/foo/a.ts");
    let id_sub = add_file(&mut graph, &mut interner, "pkg/foo/sub/b.ts");
    let id_nested = add_file(&mut graph, &mut interner, "pkg/foo/nested/c.ts");
    let id_nested_deep = add_file(&mut graph, &mut interner, "pkg/foo/nested/deep/d.ts");
    let id_other = add_file(&mut graph, &mut interner, "pkg/bar/e.ts");
    let id_sibling_prefix = add_file(&mut graph, &mut interner, "pkg/foobar/f.ts");

    let mut affected = AffectedSet::compute(&[], &graph, SelectionTask::default());
    affected.apply_deopts_with_packages(&graph, &[bazel_package_deopt("pkg/foo")], &|dir| {
        dir == "pkg/foo/nested"
    });

    assert!(affected.is_affected(id_own));
    assert!(affected.is_affected(id_sub));
    assert!(!affected.is_affected(id_nested));
    assert!(!affected.is_affected(id_nested_deep));
    assert!(!affected.is_affected(id_other));
    assert!(!affected.is_affected(id_sibling_prefix));
}

#[test]
fn apply_deopts_root_bazel_package_covers_files_outside_nested_packages() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_root = add_file(&mut graph, &mut interner, "a.ts");
    let id_dir = add_file(&mut graph, &mut interner, "scripts/b.ts");
    let id_nested = add_file(&mut graph, &mut interner, "pkg/c.ts");

    let mut affected = AffectedSet::compute(&[], &graph, SelectionTask::default());
    affected.apply_deopts_with_packages(&graph, &[bazel_package_deopt("")], &|dir| dir == "pkg");

    assert!(affected.is_affected(id_root));
    assert!(affected.is_affected(id_dir));
    assert!(!affected.is_affected(id_nested));
}

#[test]
fn apply_deopts_bazel_package_propagates_to_importers_outside_the_package() {
    use soll_graph::types::{EdgeKind, FileEdge};

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let id_lib = add_file(&mut graph, &mut interner, "pkg/foo/lib.ts");
    let id_consumer = add_file(&mut graph, &mut interner, "pkg/bar/consumer.ts");
    graph.add_edge(FileEdge {
        from: id_consumer,
        to: id_lib,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });

    let mut affected = AffectedSet::compute(&[], &graph, SelectionTask::default());
    affected.apply_deopts_with_packages(&graph, &[bazel_package_deopt("pkg/foo")], &|_| false);

    assert!(affected.is_affected(id_consumer));
}
