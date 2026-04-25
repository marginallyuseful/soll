//! Tests for ViteConfigReducer — verifies that chunk→vite.config edges are
//! correctly added to the import graph.
//!
//! The reducer reads [`VITE_CONFIG_KEY`] and [`CHUNK_KIND_KEY`] annotations from
//! existing graph nodes and wires each chunk to every vite config file found.
//! Tests cover the four scenarios from the task spec:
//!
//! 1. No chunk nodes → no-op
//! 2. No vite_config nodes → no-op
//! 3. 2 chunks + 1 vite config → 2 edges (chunk_A→config, chunk_B→config)
//! 4. Affected-set: changing vite.config reaches both chunks via BFS

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::custom::vite_config::{VITE_CONFIG_KEY, VITE_CONFIG_VALUE};
use soll_facts::types::FactsMap;
use soll_graph::reducer::builtins::bundler::{CHUNK_KIND_KEY, CHUNK_KIND_VALUE};
use soll_graph::reducer::builtins::vite_config::ViteConfigReducer;
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};

/// Run the `ViteConfigReducer` over `graph`.
///
/// Creates minimal no-op stubs for all context fields not needed by this
/// reducer (facts, vfs, topology, config, caches).
fn run_reducer(graph: &mut ImportGraph, interner: &mut Interner) {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    run_reducer_with_root(root, graph, interner);
}

/// Run the `ViteConfigReducer` over `graph` with a specific root path.
fn run_reducer_with_root(root: &Path, graph: &mut ImportGraph, interner: &mut Interner) {
    let facts = FactsMap::new();
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let reducer = ViteConfigReducer::new();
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

/// Add a vite config `FileNode` (annotated with `VITE_CONFIG_KEY`) to the graph.
fn add_vite_config_node(graph: &mut ImportGraph, path: &str, interner: &mut Interner) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let fid = FileId::from_root_relative(&rpath, interner);
    let mut annotations = Annotations::new();
    annotations.set(&VITE_CONFIG_KEY, &VITE_CONFIG_VALUE.to_owned());
    graph.add_node(FileNode {
        file_id: fid,
        path: rpath,
        annotations,
    });
    fid
}

// ─── Test 1: no chunk nodes → no-op ──────────────────────────────────────────

/// When no chunk nodes are present in the graph, the reducer must add no edges
/// even if vite config nodes exist.
#[test]
fn no_chunk_nodes_is_noop() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // A vite config node exists but no chunk nodes.
    add_vite_config_node(&mut graph, "vite.config.ts", &mut interner);
    add_source_node(&mut graph, "src/main.ts", &mut interner);

    let before_edges = graph.edge_count();

    run_reducer(&mut graph, &mut interner);

    assert_eq!(
        graph.edge_count(),
        before_edges,
        "no edges should be added when there are no chunk nodes"
    );
}

// ─── Test 2: no vite_config nodes → no-op ─────────────────────────────────────

/// When no vite config nodes are present in the graph, the reducer must add no
/// edges even if chunk nodes exist.
#[test]
fn no_vite_config_nodes_is_noop() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // Chunk nodes exist but no vite config nodes.
    add_chunk_node(&mut graph, ".soll/chunks/main.js", &mut interner);
    add_source_node(&mut graph, "src/app.ts", &mut interner);

    let before_edges = graph.edge_count();

    run_reducer(&mut graph, &mut interner);

    assert_eq!(
        graph.edge_count(),
        before_edges,
        "no edges should be added when there are no vite_config nodes"
    );
}

// ─── Test 3: 2 chunks + 1 vite config → 2 edges ───────────────────────────────

/// With two chunk nodes and one vite config node, the reducer must add two
/// Resolved edges: chunk_A→config and chunk_B→config.
#[test]
fn two_chunks_one_config_adds_two_edges() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let chunk_a = add_chunk_node(&mut graph, ".soll/chunks/chunk-a.js", &mut interner);
    let chunk_b = add_chunk_node(&mut graph, ".soll/chunks/chunk-b.js", &mut interner);
    let config = add_vite_config_node(&mut graph, "vite.config.ts", &mut interner);

    run_reducer(&mut graph, &mut interner);

    // Exactly 2 edges should have been added.
    assert_eq!(
        graph.edge_count(),
        2,
        "exactly 2 edges expected (one per chunk → config)"
    );

    // chunk_a → config
    let edges_a: Vec<_> = graph.imports(chunk_a).collect();
    let has_edge_a = edges_a
        .iter()
        .any(|e| e.to == config && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_edge_a,
        "chunk_a should have a Resolved non-type-only edge to vite.config.ts"
    );

    // chunk_b → config
    let edges_b: Vec<_> = graph.imports(chunk_b).collect();
    let has_edge_b = edges_b
        .iter()
        .any(|e| e.to == config && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_edge_b,
        "chunk_b should have a Resolved non-type-only edge to vite.config.ts"
    );
}

// ─── Test 4: affected-set — changing vite.config reaches both chunks ──────────

/// When vite.config.ts is in the changed set, BFS on the reverse graph must
/// reach both chunk nodes — confirming that the chunk→config edges are
/// correctly wired for reverse traversal.
#[test]
fn affected_set_from_vite_config_reaches_chunks() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let chunk_a = add_chunk_node(&mut graph, ".soll/chunks/chunk-a.js", &mut interner);
    let chunk_b = add_chunk_node(&mut graph, ".soll/chunks/chunk-b.js", &mut interner);
    let config = add_vite_config_node(&mut graph, "vite.config.ts", &mut interner);

    run_reducer(&mut graph, &mut interner);

    // Perform a BFS on the reverse graph starting from the config node.
    // The reverse of chunk→config is config←chunk, meaning config's
    // importers are the two chunks.
    let importers_of_config: Vec<FileId> = graph.imported_by(config).map(|e| e.from).collect();

    assert!(
        importers_of_config.contains(&chunk_a),
        "chunk_a should be an importer of vite.config.ts in the reverse graph"
    );
    assert!(
        importers_of_config.contains(&chunk_b),
        "chunk_b should be an importer of vite.config.ts in the reverse graph"
    );
}

// ─── Test 5: edge properties are correct ─────────────────────────────────────

/// Edges added by ViteConfigReducer must be `EdgeKind::Resolved`, not type-only,
/// and carry no symbol_flow.
#[test]
fn edges_have_correct_properties() {
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let chunk = add_chunk_node(&mut graph, ".soll/chunks/main.js", &mut interner);
    let config = add_vite_config_node(&mut graph, "vite.config.ts", &mut interner);

    run_reducer(&mut graph, &mut interner);

    let edges: Vec<_> = graph.imports(chunk).collect();
    assert_eq!(edges.len(), 1, "exactly one edge from chunk to config");

    let edge = edges[0];
    assert_eq!(edge.from, chunk);
    assert_eq!(edge.to, config);
    assert_eq!(edge.kind, EdgeKind::Resolved);
    assert!(!edge.is_type_only, "edge must not be type-only");
    assert!(edge.symbol_flow.is_none(), "edge must carry no symbol_flow");
}
