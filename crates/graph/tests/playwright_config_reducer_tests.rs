//! Tests for PlaywrightConfigReducer — verifies that playwright config and setup
//! files are correctly wired into browser-test nodes via directed edges.
//!
//! The reducer inspects the graph for nodes that have outgoing test→chunk edges
//! (placed by BrowserTestReducer) and nodes annotated with PLAYWRIGHT_CONFIG_KEY
//! or PLAYWRIGHT_SETUP_KEY. For every (test, config/setup) pair it adds a
//! Resolved edge.
//!
//! Tests cover the five scenarios from the task spec:
//!
//! 1. 2 test nodes (with test→chunk edges) + playwright config → 2 test→config edges
//! 2. Test nodes + setup node → test→setup edges
//! 3. Both config and setup → both edge types created
//! 4. No test nodes (no edges to chunks) → no-op
//! 5. Changing playwright.config affects tests but NOT chunks (verify BFS direction)

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::custom::playwright_config::{
    PLAYWRIGHT_CONFIG_KEY, PLAYWRIGHT_CONFIG_VALUE, PLAYWRIGHT_SETUP_KEY, PLAYWRIGHT_SETUP_VALUE,
};
use soll_facts::types::FactsMap;
use soll_graph::reducer::builtins::bundler::{CHUNK_KIND_KEY, CHUNK_KIND_VALUE};
use soll_graph::reducer::builtins::playwright_config::PlaywrightConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};

// ─── Helpers ────────────────────────────────────────────────────────────────

/// Run the `PlaywrightConfigReducer` over `graph`.
///
/// Creates minimal no-op stubs for all context fields not needed by this
/// reducer (facts, vfs, topology, config, caches).
fn run_reducer(graph: &mut ImportGraph, interner: &mut Interner) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    run_reducer_with_root(root, graph, interner);
}

/// Run the `PlaywrightConfigReducer` over `graph` with a specific root path.
fn run_reducer_with_root(root: &Path, graph: &mut ImportGraph, interner: &mut Interner) {
    let facts = FactsMap::new();
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let reducer = PlaywrightConfigReducer::new();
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

/// Add a bare `FileNode` to the graph under `path` (no annotations).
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

/// Add a chunk `FileNode` (annotated with `CHUNK_KIND_KEY = "chunk"`) to the graph.
///
/// Simulates what BundlerReducer does when it materializes chunk nodes.
fn add_chunk_node(graph: &mut ImportGraph, path: &str, interner: &mut Interner) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let fid = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set(&CHUNK_KIND_KEY, &CHUNK_KIND_VALUE.to_owned());
    graph.add_node(FileNode {
        file_id: fid,
        path: rpath,
        annotations,
    });
    fid
}

/// Add a playwright config `FileNode` (annotated with `PLAYWRIGHT_CONFIG_KEY`)
/// to the graph.
fn add_playwright_config_node(
    graph: &mut ImportGraph,
    path: &str,
    interner: &mut Interner,
) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let fid = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set(&PLAYWRIGHT_CONFIG_KEY, &PLAYWRIGHT_CONFIG_VALUE.to_owned());
    graph.add_node(FileNode {
        file_id: fid,
        path: rpath,
        annotations,
    });
    fid
}

/// Add a playwright setup `FileNode` (annotated with `PLAYWRIGHT_SETUP_KEY`)
/// to the graph.
fn add_playwright_setup_node(
    graph: &mut ImportGraph,
    path: &str,
    interner: &mut Interner,
) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let fid = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set(&PLAYWRIGHT_SETUP_KEY, &PLAYWRIGHT_SETUP_VALUE.to_owned());
    graph.add_node(FileNode {
        file_id: fid,
        path: rpath,
        annotations,
    });
    fid
}

/// Add a test→chunk edge to the graph, simulating what BrowserTestReducer does.
fn add_test_to_chunk_edge(graph: &mut ImportGraph, test: FileId, chunk: FileId) {
    graph.add_edge(FileEdge {
        from: test,
        to: chunk,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });
}

// ─── Test 1: 2 test nodes + playwright config → 2 test→config edges ──────────

/// With two test nodes (each having a test→chunk edge) and one playwright config
/// node, the reducer must add two Resolved edges: test_a→config and test_b→config.
#[test]
fn two_test_nodes_one_config_adds_two_edges() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // Create chunk node (simulating BundlerReducer output).
    let chunk = add_chunk_node(&mut graph, ".soll/chunks/main.js", &mut interner);

    // Create test file nodes.
    let test_a = add_source_node(&mut graph, "src/app-a.test.ts", &mut interner);
    let test_b = add_source_node(&mut graph, "src/app-b.test.ts", &mut interner);

    // Add test→chunk edges (simulating BrowserTestReducer output).
    add_test_to_chunk_edge(&mut graph, test_a, chunk);
    add_test_to_chunk_edge(&mut graph, test_b, chunk);

    // Create playwright config node.
    let config = add_playwright_config_node(&mut graph, "playwright.config.ts", &mut interner);

    let edges_before = graph.edge_count();

    run_reducer(&mut graph, &mut interner);

    // 2 new edges (one per test → config) should have been added.
    assert_eq!(
        graph.edge_count(),
        edges_before + 2,
        "exactly 2 test→config edges expected"
    );

    // test_a → config
    let edges_a: Vec<_> = graph.imports(test_a).collect();
    let has_edge_a = edges_a
        .iter()
        .any(|e| e.to == config && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_edge_a,
        "test_a should have a Resolved non-type-only edge to playwright.config.ts"
    );

    // test_b → config
    let edges_b: Vec<_> = graph.imports(test_b).collect();
    let has_edge_b = edges_b
        .iter()
        .any(|e| e.to == config && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_edge_b,
        "test_b should have a Resolved non-type-only edge to playwright.config.ts"
    );
}

// ─── Test 2: test nodes + setup node → test→setup edges ─────────────────────

/// With one test node (with a test→chunk edge) and one setup node, the reducer
/// must add a Resolved edge: test→setup.
#[test]
fn test_nodes_with_setup_node_adds_test_to_setup_edges() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let chunk = add_chunk_node(&mut graph, ".soll/chunks/main.js", &mut interner);
    let test = add_source_node(&mut graph, "src/app.test.ts", &mut interner);
    add_test_to_chunk_edge(&mut graph, test, chunk);

    let setup = add_playwright_setup_node(&mut graph, "global-setup.ts", &mut interner);

    let edges_before = graph.edge_count();

    run_reducer(&mut graph, &mut interner);

    assert_eq!(
        graph.edge_count(),
        edges_before + 1,
        "exactly 1 test→setup edge expected"
    );

    let edges: Vec<_> = graph.imports(test).collect();
    let has_edge = edges
        .iter()
        .any(|e| e.to == setup && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_edge,
        "test should have a Resolved non-type-only edge to global-setup.ts"
    );
}

// ─── Test 3: both config and setup → both edge types created ─────────────────

/// With one test node, one playwright config, and one setup node, the reducer
/// must add both a test→config edge and a test→setup edge.
#[test]
fn test_node_with_both_config_and_setup_adds_both_edge_types() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let chunk = add_chunk_node(&mut graph, ".soll/chunks/main.js", &mut interner);
    let test = add_source_node(&mut graph, "src/app.test.ts", &mut interner);
    add_test_to_chunk_edge(&mut graph, test, chunk);

    let config = add_playwright_config_node(&mut graph, "playwright.config.ts", &mut interner);
    let setup = add_playwright_setup_node(&mut graph, "global-setup.ts", &mut interner);

    let edges_before = graph.edge_count();

    run_reducer(&mut graph, &mut interner);

    // 2 new edges: test→config and test→setup.
    assert_eq!(
        graph.edge_count(),
        edges_before + 2,
        "exactly 2 edges expected (test→config and test→setup)"
    );

    let edges: Vec<_> = graph.imports(test).collect();

    let has_config_edge = edges
        .iter()
        .any(|e| e.to == config && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_config_edge,
        "test should have a Resolved edge to playwright.config.ts"
    );

    let has_setup_edge = edges
        .iter()
        .any(|e| e.to == setup && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_setup_edge,
        "test should have a Resolved edge to global-setup.ts"
    );
}

// ─── Test 4: no test nodes → no-op ──────────────────────────────────────────

/// When no nodes have outgoing edges to chunk nodes, the reducer must add no
/// edges even if playwright config/setup nodes exist.
#[test]
fn no_test_nodes_is_noop() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // Source node with no test→chunk edge.
    add_source_node(&mut graph, "src/app.ts", &mut interner);

    // Playwright config and setup nodes exist.
    add_playwright_config_node(&mut graph, "playwright.config.ts", &mut interner);
    add_playwright_setup_node(&mut graph, "global-setup.ts", &mut interner);

    let edges_before = graph.edge_count();

    run_reducer(&mut graph, &mut interner);

    assert_eq!(
        graph.edge_count(),
        edges_before,
        "no edges should be added when no test nodes (nodes with test→chunk edges) exist"
    );
}

// ─── Test 5: changing playwright.config affects tests but NOT chunks ──────────

/// When playwright.config.ts is in the changed set, BFS on the reverse graph
/// must reach test nodes via the test→config edges — but chunk nodes must NOT
/// appear as importers of playwright.config.ts (chunks depend on the config
/// file only indirectly through the tests, not directly).
///
/// This verifies the edge direction is correct: test→config, not config→test
/// or chunk→config.
#[test]
fn playwright_config_affects_tests_not_chunks() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let chunk = add_chunk_node(&mut graph, ".soll/chunks/main.js", &mut interner);
    let test = add_source_node(&mut graph, "src/app.test.ts", &mut interner);
    add_test_to_chunk_edge(&mut graph, test, chunk);

    let config = add_playwright_config_node(&mut graph, "playwright.config.ts", &mut interner);

    run_reducer(&mut graph, &mut interner);

    // The reverse graph (imported_by) of playwright.config.ts should contain
    // the test node, confirming that changing the config reaches the test.
    let importers_of_config: Vec<FileId> = graph.imported_by(config).map(|e| e.from).collect();
    assert!(
        importers_of_config.contains(&test),
        "test node should be an importer of playwright.config.ts in the reverse graph"
    );

    // The chunk node must NOT be a direct importer of the config. Chunks depend
    // on source files via BundlerReducer edges; they are not wired to the config.
    assert!(
        !importers_of_config.contains(&chunk),
        "chunk node must NOT be a direct importer of playwright.config.ts"
    );

    // Verify direction: test→config edge exists (forward), not config→test.
    let test_imports: Vec<_> = graph.imports(test).collect();
    let has_forward_edge = test_imports
        .iter()
        .any(|e| e.to == config && e.kind == EdgeKind::Resolved);
    assert!(has_forward_edge, "forward edge test→config must exist");

    let config_imports: Vec<_> = graph.imports(config).collect();
    let has_reverse_edge = config_imports.iter().any(|e| e.to == test);
    assert!(
        !has_reverse_edge,
        "no edge should exist in the direction config→test"
    );
}
