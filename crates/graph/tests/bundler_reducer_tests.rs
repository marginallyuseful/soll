//! Tests for BundlerReducer — verifies that plugin snapshot data is correctly
//! materialized into the import graph as chunk nodes and chunk→source edges.
//!
//! Tests use a temporary directory as the workspace root and write real
//! `PluginSnapshot` blobs via `soll_store::plugin_store::write_snapshot`.
//! This exercises the full round-trip: serialize → persist → read → reduce.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::types::FactsMap;
use soll_graph::reducer::builtins::bundler::{BundlerReducer, CHUNK_KIND_KEY, CHUNK_KIND_VALUE};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};
use soll_store::plugin_store::{
    write_snapshot, PluginEdge, PluginNode, PluginSnapshot, PLUGIN_STORE_SCHEMA_VERSION,
};

/// Run the `BundlerReducer` over `graph` using `root` as the workspace root.
///
/// Creates minimal no-op stubs for all context fields not needed by this
/// reducer (facts, vfs, topology, config, caches).
fn run_reducer(root: &Path, graph: &mut ImportGraph, interner: &mut Interner) {
    let facts = FactsMap::new();
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let reducer = BundlerReducer::new();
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

/// Add a bare `FileNode` to the graph under `path`.
fn add_node(graph: &mut ImportGraph, path: &str, interner: &mut Interner) -> FileId {
    let rpath = RootRelativePath::new(path.to_owned());
    let fid = FileId::from_root_relative(&rpath, interner);
    graph.add_node(FileNode {
        file_id: fid,
        path: rpath,
        annotations: Annotations::new(),
    });
    fid
}

/// Build a minimal `PluginSnapshot` with the given nodes and edges.
fn make_snapshot(nodes: Vec<PluginNode>, edges: Vec<PluginEdge>) -> PluginSnapshot {
    PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes,
        edges,
    }
}

// ─── Test 1: no snapshot → no-op ─────────────────────────────────────────────

/// When no bundler snapshot exists in the plugin store, the reducer must not
/// touch the graph — no nodes or edges are added.
#[test]
fn reduce_with_empty_store_is_noop() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    // Pre-populate with a regular source file so the graph is non-empty.
    add_node(&mut graph, "src/app.ts", &mut interner);
    let before_nodes = graph.node_count();
    let before_edges = graph.edge_count();

    run_reducer(root, &mut graph, &mut interner);

    assert_eq!(
        graph.node_count(),
        before_nodes,
        "no nodes should be added when no snapshot exists"
    );
    assert_eq!(
        graph.edge_count(),
        before_edges,
        "no edges should be added when no snapshot exists"
    );
}

// ─── Test 2: chunk nodes land with correct annotations ───────────────────────

/// A `PluginNode` in the snapshot must become a `FileNode` in the graph with
/// its annotations (including the typed `CHUNK_KIND_KEY`) restored.
#[test]
fn reduce_adds_chunk_nodes_with_annotations() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    // Build a snapshot with a single chunk node carrying a kind annotation.
    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // Build the annotation bytes the same way BundlerReducer will write them:
    // set CHUNK_KIND_KEY on a temporary Annotations bag, then extract the raw entries.
    let mut ann = Annotations::new();
    ann.set(&CHUNK_KIND_KEY, &CHUNK_KIND_VALUE.to_owned());
    let raw_entries: Vec<soll_store::types::CachedAnnotation> = ann
        .raw_entries()
        .iter()
        .map(|e| soll_store::types::CachedAnnotation {
            key: e.key.clone(),
            value: e.value.clone(),
        })
        .collect();

    let snapshot = make_snapshot(
        vec![PluginNode {
            path: ".soll/chunks/main.js".to_owned(),
            annotations: raw_entries,
        }],
        vec![],
    );
    write_snapshot(root, "bundler", &snapshot).expect("write snapshot");

    run_reducer(root, &mut graph, &mut interner);

    // The chunk node should now exist.
    let rpath = RootRelativePath::new(".soll/chunks/main.js".to_owned());
    let chunk_fid = FileId::from_root_relative(&rpath, &mut interner);
    let node = graph
        .node(chunk_fid)
        .expect("chunk node should be in graph");
    assert_eq!(node.path.as_str(), ".soll/chunks/main.js");

    // The CHUNK_KIND_KEY annotation should round-trip correctly.
    let kind: Option<String> = node.annotations.get(&CHUNK_KIND_KEY);
    assert_eq!(
        kind.as_deref(),
        Some(CHUNK_KIND_VALUE),
        "chunk node should carry kind='chunk' annotation"
    );
}

// ─── Test 3: edges are added from chunk to source ────────────────────────────

/// `PluginEdge`s in the snapshot create `FileEdge`s (Resolved, not type-only)
/// between the chunk node and its source files in the graph.
#[test]
fn reduce_adds_chunk_to_source_edges() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // Pre-populate source nodes that the chunk will reference.
    let src_id = add_node(&mut graph, "src/app.ts", &mut interner);

    let snapshot = make_snapshot(
        vec![PluginNode {
            path: ".soll/chunks/main.js".to_owned(),
            annotations: vec![],
        }],
        vec![PluginEdge {
            from: ".soll/chunks/main.js".to_owned(),
            to: "src/app.ts".to_owned(),
        }],
    );
    write_snapshot(root, "bundler", &snapshot).expect("write snapshot");

    run_reducer(root, &mut graph, &mut interner);

    let rpath = RootRelativePath::new(".soll/chunks/main.js".to_owned());
    let chunk_fid = FileId::from_root_relative(&rpath, &mut interner);

    // Verify the chunk node was added.
    assert!(
        graph.node(chunk_fid).is_some(),
        "chunk node should be present in the graph"
    );

    // Verify the edge chunk → src/app.ts exists with the correct kind.
    let edges: Vec<_> = graph.imports(chunk_fid).collect();
    let has_edge = edges
        .iter()
        .any(|e| e.to == src_id && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_edge,
        "chunk node should have a Resolved non-type-only edge to src/app.ts"
    );
}

// ─── Test 4: edges for missing sources are silently skipped ──────────────────

/// When a `PluginEdge` references a target path that does not exist in the
/// graph, that edge is silently dropped — the chunk node is still created.
#[test]
fn reduce_skips_edges_for_missing_sources() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();
    // "src/missing.ts" is intentionally NOT added to the graph.

    let snapshot = make_snapshot(
        vec![PluginNode {
            path: ".soll/chunks/lazy.js".to_owned(),
            annotations: vec![],
        }],
        vec![PluginEdge {
            from: ".soll/chunks/lazy.js".to_owned(),
            to: "src/missing.ts".to_owned(),
        }],
    );
    write_snapshot(root, "bundler", &snapshot).expect("write snapshot");

    run_reducer(root, &mut graph, &mut interner);

    let rpath = RootRelativePath::new(".soll/chunks/lazy.js".to_owned());
    let chunk_fid = FileId::from_root_relative(&rpath, &mut interner);

    // Node is still created.
    assert!(
        graph.node(chunk_fid).is_some(),
        "chunk node should be created even when edge target is absent"
    );

    // But the edge should not exist — no edge to an unknown node.
    let edges: Vec<_> = graph.imports(chunk_fid).collect();
    assert!(
        edges.is_empty(),
        "edge to unknown source should be silently skipped"
    );
}

// ─── Test 5: re-running with a different snapshot replaces old nodes ──────────

/// Running the reducer a second time with a different snapshot clears all
/// previous chunk nodes before adding the new ones (full replacement semantics).
#[test]
fn reduce_replaces_previous_chunk_nodes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // First run: snapshot contains chunk-v1.
    let snapshot_v1 = make_snapshot(
        vec![PluginNode {
            path: ".soll/chunks/v1.js".to_owned(),
            annotations: {
                let mut ann = Annotations::new();
                ann.set(&CHUNK_KIND_KEY, &CHUNK_KIND_VALUE.to_owned());
                ann.raw_entries()
                    .iter()
                    .map(|e| soll_store::types::CachedAnnotation {
                        key: e.key.clone(),
                        value: e.value.clone(),
                    })
                    .collect()
            },
        }],
        vec![],
    );
    write_snapshot(root, "bundler", &snapshot_v1).expect("write snapshot v1");
    run_reducer(root, &mut graph, &mut interner);

    let rpath_v1 = RootRelativePath::new(".soll/chunks/v1.js".to_owned());
    let v1_fid = FileId::from_root_relative(&rpath_v1, &mut interner);
    assert!(
        graph.node(v1_fid).is_some(),
        "v1 chunk node should be in graph after first run"
    );

    // Second run: snapshot now contains chunk-v2 (different path).
    let snapshot_v2 = make_snapshot(
        vec![PluginNode {
            path: ".soll/chunks/v2.js".to_owned(),
            annotations: {
                let mut ann = Annotations::new();
                ann.set(&CHUNK_KIND_KEY, &CHUNK_KIND_VALUE.to_owned());
                ann.raw_entries()
                    .iter()
                    .map(|e| soll_store::types::CachedAnnotation {
                        key: e.key.clone(),
                        value: e.value.clone(),
                    })
                    .collect()
            },
        }],
        vec![],
    );
    write_snapshot(root, "bundler", &snapshot_v2).expect("write snapshot v2");
    run_reducer(root, &mut graph, &mut interner);

    let rpath_v2 = RootRelativePath::new(".soll/chunks/v2.js".to_owned());
    let v2_fid = FileId::from_root_relative(&rpath_v2, &mut interner);

    // v2 node must exist.
    assert!(
        graph.node(v2_fid).is_some(),
        "v2 chunk node should be in graph after second run"
    );

    // v1 node must be gone (replaced).
    assert!(
        graph.node(v1_fid).is_none(),
        "v1 chunk node should have been removed by second run"
    );

    // Exactly one chunk node must exist — confirming full replacement, not
    // accumulation: v1 was removed and v2 was added, leaving a total of 1.
    let chunk_count = graph
        .nodes_by_path()
        .filter(|n| n.annotations.get(&CHUNK_KIND_KEY).as_deref() == Some(CHUNK_KIND_VALUE))
        .count();
    assert_eq!(
        chunk_count, 1,
        "exactly one chunk node should remain after replacement (got {chunk_count})"
    );
}
