//! Tests for `TsconfigDepReducer` — verifies that tsconfig dependency edges
//! are correctly wired into the import graph.
//!
//! Tests use a temporary directory as the workspace root and write real
//! `tsconfig.json` files to disk because `TsconfigStore::paths_for_file`
//! reads via the VFS. `OsFs` is used to hit the real filesystem.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::vfs::OsFs;
use soll_core::{DiagnosticBag, FileId, Interner, WorkspaceTopology};
use soll_facts::custom::tsconfig_dep::{
    TSCONFIG_DEP_KEY, TSCONFIG_DEP_VALUE, TSCONFIG_EXTENDS_KEY,
};
use soll_facts::types::FactsMap;
use soll_graph::reducer::builtins::tsconfig_dep::TsconfigDepReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};

/// Run the `TsconfigDepReducer` over `graph` using `root` as the workspace root.
///
/// Uses `OsFs` because TsconfigStore reads tsconfig.json from the real filesystem.
fn run_reducer(root: &Path, graph: &mut ImportGraph, interner: &mut Interner) {
    let facts = FactsMap::new();
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let fs = OsFs;
    let topology = WorkspaceTopology::empty();
    let reducer = TsconfigDepReducer::new();
    let mut ctx = ReducerContext {
        graph,
        facts: &facts,
        interner,
        vfs: &fs,
        root,
        diagnostics: &mut diag,
        topology: &topology,
        file_set: None,
        extension_index: None,
        config: None,
        reducer_cache: &mut cache,
    };
    reducer.reduce(&mut ctx);
}

/// Add a bare source file `FileNode` to the graph.
fn add_source_node(graph: &mut ImportGraph, path: &str, interner: &mut Interner) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let fid = FileId::from_root_relative(&rpath, interner);
    graph.add_node(FileNode {
        file_id: fid,
        path: rpath,
        annotations: Annotations::new(),
    });
    fid
}

/// Add a tsconfig `FileNode` to the graph with `TSCONFIG_DEP_KEY` annotation.
/// Optionally set `TSCONFIG_EXTENDS_KEY` if `extends` is `Some`.
fn add_tsconfig_node(
    graph: &mut ImportGraph,
    path: &str,
    extends: Option<&str>,
    interner: &mut Interner,
) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let fid = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set(&TSCONFIG_DEP_KEY, &TSCONFIG_DEP_VALUE.to_owned());
    if let Some(ext) = extends {
        annotations.set(&TSCONFIG_EXTENDS_KEY, &ext.to_owned());
    }
    graph.add_node(FileNode {
        file_id: fid,
        path: rpath,
        annotations,
    });
    fid
}

// ─── Test 1: single tsconfig + 2 source files → 2 edges ────────────────────

/// When a single tsconfig.json exists at the root and two source files are in the
/// graph, the reducer should add source→tsconfig edges for both files.
#[test]
fn single_tsconfig_two_source_files_two_edges() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    // Write a real tsconfig.json to disk so TsconfigStore can discover it.
    std::fs::write(root.join("tsconfig.json"), r#"{ "compilerOptions": {} }"#)
        .expect("write tsconfig.json");

    // Create the source file directories so TsconfigStore walk-up finds tsconfig.json.
    std::fs::create_dir_all(root.join("src")).expect("create src dir");

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let src_a = add_source_node(&mut graph, "src/a.ts", &mut interner);
    let src_b = add_source_node(&mut graph, "src/b.ts", &mut interner);
    let tsconfig_id = add_tsconfig_node(&mut graph, "tsconfig.json", None, &mut interner);

    run_reducer(root, &mut graph, &mut interner);

    // Verify source→tsconfig edges exist for both source files.
    let a_edges: Vec<_> = graph.imports(src_a).collect();
    assert!(
        a_edges
            .iter()
            .any(|e| e.to == tsconfig_id && e.kind == EdgeKind::Resolved),
        "src/a.ts should have an edge to tsconfig.json"
    );

    let b_edges: Vec<_> = graph.imports(src_b).collect();
    assert!(
        b_edges
            .iter()
            .any(|e| e.to == tsconfig_id && e.kind == EdgeKind::Resolved),
        "src/b.ts should have an edge to tsconfig.json"
    );
}

// ─── Test 2: monorepo scoped ─────────────────────────────────────────────────

/// Two tsconfigs in different directories — source files in each subtree should
/// edge to their own tsconfig only.
#[test]
fn monorepo_scoped_tsconfig_edges() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    // Create two packages with their own tsconfig.json.
    std::fs::create_dir_all(root.join("packages/app/src")).expect("create app dir");
    std::fs::create_dir_all(root.join("packages/lib/src")).expect("create lib dir");

    std::fs::write(
        root.join("packages/app/tsconfig.json"),
        r#"{ "compilerOptions": {} }"#,
    )
    .expect("write app tsconfig");

    std::fs::write(
        root.join("packages/lib/tsconfig.json"),
        r#"{ "compilerOptions": {} }"#,
    )
    .expect("write lib tsconfig");

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let app_src = add_source_node(&mut graph, "packages/app/src/index.ts", &mut interner);
    let lib_src = add_source_node(&mut graph, "packages/lib/src/index.ts", &mut interner);
    let app_tsconfig = add_tsconfig_node(
        &mut graph,
        "packages/app/tsconfig.json",
        None,
        &mut interner,
    );
    let lib_tsconfig = add_tsconfig_node(
        &mut graph,
        "packages/lib/tsconfig.json",
        None,
        &mut interner,
    );

    run_reducer(root, &mut graph, &mut interner);

    // app source → app tsconfig
    let app_edges: Vec<_> = graph.imports(app_src).collect();
    assert!(
        app_edges
            .iter()
            .any(|e| e.to == app_tsconfig && e.kind == EdgeKind::Resolved),
        "app source should edge to app tsconfig"
    );
    assert!(
        !app_edges.iter().any(|e| e.to == lib_tsconfig),
        "app source should NOT edge to lib tsconfig"
    );

    // lib source → lib tsconfig
    let lib_edges: Vec<_> = graph.imports(lib_src).collect();
    assert!(
        lib_edges
            .iter()
            .any(|e| e.to == lib_tsconfig && e.kind == EdgeKind::Resolved),
        "lib source should edge to lib tsconfig"
    );
    assert!(
        !lib_edges.iter().any(|e| e.to == app_tsconfig),
        "lib source should NOT edge to app tsconfig"
    );
}

// ─── Test 3: extends chain ───────────────────────────────────────────────────

/// tsconfig.json extends tsconfig.base.json — both exist as nodes.
/// Verifies: tsconfig→base edge created, source→tsconfig edge created,
/// and BFS from tsconfig.base.json reaches source files.
#[test]
fn extends_chain_edges() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    // Write real tsconfig files with extends chain.
    std::fs::write(
        root.join("tsconfig.base.json"),
        r#"{ "compilerOptions": { "strict": true } }"#,
    )
    .expect("write tsconfig.base.json");

    std::fs::write(
        root.join("tsconfig.json"),
        r#"{ "extends": "./tsconfig.base.json", "compilerOptions": {} }"#,
    )
    .expect("write tsconfig.json");

    std::fs::create_dir_all(root.join("src")).expect("create src dir");

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let src_id = add_source_node(&mut graph, "src/app.ts", &mut interner);
    let tsconfig_id = add_tsconfig_node(
        &mut graph,
        "tsconfig.json",
        Some("./tsconfig.base.json"),
        &mut interner,
    );
    let base_id = add_tsconfig_node(&mut graph, "tsconfig.base.json", None, &mut interner);

    run_reducer(root, &mut graph, &mut interner);

    // source → tsconfig edge
    let src_edges: Vec<_> = graph.imports(src_id).collect();
    assert!(
        src_edges
            .iter()
            .any(|e| e.to == tsconfig_id && e.kind == EdgeKind::Resolved),
        "source should edge to tsconfig.json"
    );

    // tsconfig → base edge
    let tsconfig_edges: Vec<_> = graph.imports(tsconfig_id).collect();
    assert!(
        tsconfig_edges
            .iter()
            .any(|e| e.to == base_id && e.kind == EdgeKind::Resolved),
        "tsconfig.json should edge to tsconfig.base.json"
    );

    // BFS from base should reach source: base ← tsconfig ← source
    // (via imported_by reverse edges)
    let base_importers: Vec<_> = graph.imported_by(base_id).collect();
    assert!(
        base_importers.iter().any(|e| e.from == tsconfig_id),
        "tsconfig.json should appear as importer of tsconfig.base.json"
    );

    let tsconfig_importers: Vec<_> = graph.imported_by(tsconfig_id).collect();
    assert!(
        tsconfig_importers.iter().any(|e| e.from == src_id),
        "source should appear as importer of tsconfig.json"
    );
}

// ─── Test 4: no tsconfig nodes → no-op ──────────────────────────────────────

/// When there are no nodes with TSCONFIG_DEP_KEY in the graph, the reducer
/// should not add any edges.
#[test]
fn no_tsconfig_nodes_is_noop() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    add_source_node(&mut graph, "src/a.ts", &mut interner);
    add_source_node(&mut graph, "src/b.ts", &mut interner);

    let before_edges = graph.edge_count();

    run_reducer(root, &mut graph, &mut interner);

    assert_eq!(
        graph.edge_count(),
        before_edges,
        "no edges should be added when no tsconfig nodes exist"
    );
}
