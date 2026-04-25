//! Tests for BrowserTestReducer — verifies that browser-test plugin snapshot
//! data is correctly materialized as test→chunk edges in the import graph.
//!
//! Tests use a temporary directory as the workspace root and write real
//! `PluginSnapshot` blobs via `soll_store::plugin_store::write_snapshot`.
//! This exercises the full round-trip: serialize → persist → read → reduce.
//!
//! Several tests pre-populate the graph with chunk nodes to simulate
//! BundlerReducer having already run — BrowserTestReducer depends on chunk
//! nodes existing so it can validate target existence.

use std::path::Path;

use soll_core::annotations::Annotations;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs, WorkspaceTopology};
use soll_facts::types::FactsMap;
use soll_graph::reducer::builtins::browser_test::BrowserTestReducer;
use soll_graph::reducer::builtins::bundler::{BundlerReducer, CHUNK_KIND_KEY, CHUNK_KIND_VALUE};
use soll_graph::reducer::cache::ReducerCache;
use soll_graph::reducer::traits::GraphReducer;
use soll_graph::reducer::types::ReducerContext;
use soll_graph::types::{EdgeKind, FileNode, ImportGraph};
use soll_store::plugin_store::{
    write_snapshot, PluginEdge, PluginNode, PluginSnapshot, PLUGIN_STORE_SCHEMA_VERSION,
};

// ─── Helpers ────────────────────────────────────────────────────────────────

/// Run the `BrowserTestReducer` over `graph` using `root` as the workspace root.
///
/// Creates minimal no-op stubs for all context fields not needed by this
/// reducer (facts, vfs, topology, config, caches).
fn run_browser_test_reducer(root: &Path, graph: &mut ImportGraph, interner: &mut Interner) {
    let facts = FactsMap::new();
    let mut diag = DiagnosticBag::new();
    let mut cache = ReducerCache::new();
    let fs = MemoryFs::new();
    let topology = WorkspaceTopology::empty();
    let reducer = BrowserTestReducer::new();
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

/// Run the `BundlerReducer` over `graph` using `root` as the workspace root.
///
/// Used in chain tests to simulate BundlerReducer having already run before
/// BrowserTestReducer, populating chunk nodes in the graph.
fn run_bundler_reducer(root: &Path, graph: &mut ImportGraph, interner: &mut Interner) {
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

/// Add a chunk `FileNode` (carrying CHUNK_KIND_KEY annotation) to the graph.
///
/// Simulates what BundlerReducer does when it materializes chunk nodes, so that
/// BrowserTestReducer tests can validate chunk target existence without running
/// the full BundlerReducer.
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

/// Build a minimal `PluginSnapshot` with the given nodes and edges.
fn make_snapshot(nodes: Vec<PluginNode>, edges: Vec<PluginEdge>) -> PluginSnapshot {
    PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes,
        edges,
    }
}

/// Build a `PluginNode` with annotations from raw string key-value pairs.
///
/// Simulates the annotation path used by the NAPI `addNode` JS API, where
/// callers pass `annotations: { type: "chunk", contentHash: "abc123" }`.
/// Each value is serialized as a postcard string with a `TypeTag::String`
/// leading byte, matching the encoding in `SollInner::add_node_with_annotations`.
fn make_plugin_node_from_js_annotations(path: &str, annotations: &[(&str, &str)]) -> PluginNode {
    use soll_core::annotations::TypeTag;

    let cached = annotations
        .iter()
        .map(|(key, value)| {
            let payload = postcard::to_allocvec(value).expect("postcard string serialization");
            let mut bytes = Vec::with_capacity(1 + payload.len());
            bytes.push(TypeTag::String as u8);
            bytes.extend_from_slice(&payload);
            soll_store::types::CachedAnnotation {
                key: key.to_string(),
                value: bytes,
            }
        })
        .collect();

    PluginNode {
        path: path.to_owned(),
        annotations: cached,
    }
}

// ─── Test 1: no snapshot → no-op ─────────────────────────────────────────────

/// When no browser-test snapshot exists in the plugin store, the reducer must
/// not touch the graph — no nodes or edges are added or removed.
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

    run_browser_test_reducer(root, &mut graph, &mut interner);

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

// ─── Test 2: edges are added from test to chunk ───────────────────────────────

/// `PluginEdge`s in the snapshot create `FileEdge`s (Resolved, not type-only)
/// from test files to chunk nodes that already exist in the graph.
#[test]
fn reduce_adds_test_to_chunk_edges() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // Pre-populate a chunk node (simulating BundlerReducer having run).
    let chunk_fid = add_chunk_node(&mut graph, ".soll/chunks/main.js", &mut interner);
    // Pre-populate the test file node too.
    let test_fid = add_node(&mut graph, "src/app.test.ts", &mut interner);

    let snapshot = make_snapshot(
        vec![],
        vec![PluginEdge {
            from: "src/app.test.ts".to_owned(),
            to: ".soll/chunks/main.js".to_owned(),
        }],
    );
    write_snapshot(root, "browser-test", &snapshot).expect("write snapshot");

    run_browser_test_reducer(root, &mut graph, &mut interner);

    // Verify the edge test → chunk exists with the correct kind.
    let edges: Vec<_> = graph.imports(test_fid).collect();
    let has_edge = edges
        .iter()
        .any(|e| e.to == chunk_fid && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_edge,
        "test node should have a Resolved non-type-only edge to the chunk node"
    );
}

// ─── Test 3: edge to missing chunk is silently skipped ───────────────────────

/// When a `PluginEdge` references a target chunk path that does not exist in
/// the graph (stale snapshot), that edge is silently dropped.
#[test]
fn reduce_skips_edges_when_chunk_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // Pre-populate the test file node but NOT any chunk node.
    let test_fid = add_node(&mut graph, "src/app.test.ts", &mut interner);

    let snapshot = make_snapshot(
        vec![],
        vec![PluginEdge {
            from: "src/app.test.ts".to_owned(),
            to: ".soll/chunks/stale-chunk.js".to_owned(),
        }],
    );
    write_snapshot(root, "browser-test", &snapshot).expect("write snapshot");

    run_browser_test_reducer(root, &mut graph, &mut interner);

    // The test node should have no edges since the chunk node doesn't exist.
    let edges: Vec<_> = graph.imports(test_fid).collect();
    assert!(
        edges.is_empty(),
        "edge to unknown/stale chunk should be silently skipped"
    );
}

// ─── Test 4: test node is auto-created if not in graph ───────────────────────

/// When the test file node referenced by a `PluginEdge` does not yet exist in
/// the graph, BrowserTestReducer auto-creates it before adding the edge.
#[test]
fn reduce_auto_creates_test_nodes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // Pre-populate the chunk node but NOT the test file node.
    add_chunk_node(&mut graph, ".soll/chunks/main.js", &mut interner);

    let snapshot = make_snapshot(
        vec![],
        vec![PluginEdge {
            from: "src/new.test.ts".to_owned(),
            to: ".soll/chunks/main.js".to_owned(),
        }],
    );
    write_snapshot(root, "browser-test", &snapshot).expect("write snapshot");

    run_browser_test_reducer(root, &mut graph, &mut interner);

    // The test node should have been auto-created.
    let rpath = RootRelativePath::new("src/new.test.ts".to_owned());
    let test_fid = FileId::from_root_relative(&rpath, &mut interner);
    assert!(
        graph.node(test_fid).is_some(),
        "test file node should be auto-created when not already in graph"
    );

    // And the edge should exist.
    let chunk_rpath = RootRelativePath::new(".soll/chunks/main.js".to_owned());
    let chunk_fid = FileId::from_root_relative(&chunk_rpath, &mut interner);
    let edges: Vec<_> = graph.imports(test_fid).collect();
    let has_edge = edges
        .iter()
        .any(|e| e.to == chunk_fid && e.kind == EdgeKind::Resolved && !e.is_type_only);
    assert!(
        has_edge,
        "auto-created test node should have an edge to the chunk"
    );
}

// ─── Test 5: full source→chunk→test chain is traversable ─────────────────────

/// End-to-end chain test: a source file change should propagate through the
/// chunk (added by BundlerReducer) to reach the test file (added by
/// BrowserTestReducer). Verifies that `affected_set` naturally traverses the
/// full source→chunk→test path.
#[test]
fn affected_set_traverses_test_chunk_source_chain() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // 1. Add source file (regular discovered source).
    let src_fid = add_node(&mut graph, "src/utils.ts", &mut interner);

    // 2. Write bundler snapshot: chunk → src/utils.ts.
    //    Include a kind annotation so BundlerReducer marks it as a chunk.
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

    let bundler_snapshot = make_snapshot(
        vec![PluginNode {
            path: ".soll/chunks/utils.js".to_owned(),
            annotations: raw_entries,
        }],
        vec![PluginEdge {
            from: ".soll/chunks/utils.js".to_owned(),
            to: "src/utils.ts".to_owned(),
        }],
    );
    write_snapshot(root, "bundler", &bundler_snapshot).expect("write bundler snapshot");
    run_bundler_reducer(root, &mut graph, &mut interner);

    // 3. Write browser-test snapshot: test → chunk.
    let browser_test_snapshot = make_snapshot(
        vec![],
        vec![PluginEdge {
            from: "src/utils.test.ts".to_owned(),
            to: ".soll/chunks/utils.js".to_owned(),
        }],
    );
    write_snapshot(root, "browser-test", &browser_test_snapshot)
        .expect("write browser-test snapshot");
    run_browser_test_reducer(root, &mut graph, &mut interner);

    // 4. Verify the full chain exists in the graph.
    //    chunk should import src/utils.ts.
    let chunk_rpath = RootRelativePath::new(".soll/chunks/utils.js".to_owned());
    let chunk_fid = FileId::from_root_relative(&chunk_rpath, &mut interner);

    let chunk_imports: Vec<_> = graph.imports(chunk_fid).collect();
    assert!(
        chunk_imports.iter().any(|e| e.to == src_fid),
        "chunk should have an edge to src/utils.ts"
    );

    //    test should import the chunk.
    let test_rpath = RootRelativePath::new("src/utils.test.ts".to_owned());
    let test_fid = FileId::from_root_relative(&test_rpath, &mut interner);

    let test_imports: Vec<_> = graph.imports(test_fid).collect();
    assert!(
        test_imports.iter().any(|e| e.to == chunk_fid),
        "test should have an edge to the chunk"
    );

    // 5. Check that imported_by(src_fid) → chunk and imported_by(chunk_fid) → test.
    //    This mirrors what affected_set traversal would see when src/utils.ts changes.
    let src_imported_by: Vec<_> = graph.imported_by(src_fid).collect();
    assert!(
        src_imported_by.iter().any(|e| e.from == chunk_fid),
        "chunk should appear as an importer of src/utils.ts"
    );

    let chunk_imported_by: Vec<_> = graph.imported_by(chunk_fid).collect();
    assert!(
        chunk_imported_by.iter().any(|e| e.from == test_fid),
        "test should appear as an importer of the chunk"
    );
}

// ─── Test: JS API annotation roundtrip ─────────────────────────────────────

/// Verifies that annotations written using the JS API convention (string
/// key-value pairs like `{ type: "chunk" }`) survive the full roundtrip:
/// JS `addNode` serialization → plugin store → `BundlerReducer` load →
/// `BrowserTestReducer` chunk validation.
///
/// This guards against annotation key mismatches between the JS API and the
/// Rust constants (`CHUNK_KIND_KEY`). A previous bug used `"kind"` in Rust
/// but `"type"` in JS, causing `BrowserTestReducer` to silently skip all
/// edges because chunk nodes failed the annotation check.
#[test]
fn js_api_annotation_roundtrip_enables_browser_test_edges() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    // 1. Add a source file node.
    let _src_fid = add_node(&mut graph, "src/app.tsx", &mut interner);

    // 2. Write a bundler snapshot using the JS API annotation convention.
    //    The JS API writes { type: "chunk", contentHash: "abc123" }.
    let bundler_snapshot = make_snapshot(
        vec![make_plugin_node_from_js_annotations(
            "dist/chunks/app.js",
            &[("type", "chunk"), ("contentHash", "abc123")],
        )],
        vec![PluginEdge {
            from: "dist/chunks/app.js".to_owned(),
            to: "src/app.tsx".to_owned(),
        }],
    );
    write_snapshot(root, "bundler", &bundler_snapshot).expect("write bundler snapshot");
    run_bundler_reducer(root, &mut graph, &mut interner);

    // 3. Verify the BundlerReducer restored the chunk node with correct annotation.
    let chunk_rpath = RootRelativePath::new("dist/chunks/app.js".to_owned());
    let chunk_fid = FileId::from_root_relative(&chunk_rpath, &mut interner);
    let chunk_node = graph
        .node(chunk_fid)
        .expect("chunk node should exist after BundlerReducer");
    assert_eq!(
        chunk_node.annotations.get(&CHUNK_KIND_KEY).as_deref(),
        Some(CHUNK_KIND_VALUE),
        "CHUNK_KIND_KEY annotation must match the JS API convention"
    );

    // 4. Write a browser-test snapshot: test → chunk.
    let browser_test_snapshot = make_snapshot(
        vec![],
        vec![PluginEdge {
            from: "e2e/app.spec.ts".to_owned(),
            to: "dist/chunks/app.js".to_owned(),
        }],
    );
    write_snapshot(root, "browser-test", &browser_test_snapshot)
        .expect("write browser-test snapshot");
    run_browser_test_reducer(root, &mut graph, &mut interner);

    // 5. Verify BrowserTestReducer added the test→chunk edge.
    let test_rpath = RootRelativePath::new("e2e/app.spec.ts".to_owned());
    let test_fid = FileId::from_root_relative(&test_rpath, &mut interner);
    let test_imports: Vec<_> = graph.imports(test_fid).collect();
    assert!(
        test_imports.iter().any(|e| e.to == chunk_fid),
        "BrowserTestReducer must add test→chunk edge when chunk annotation \
         was written using JS API convention (key = \"type\", not \"kind\")"
    );
}
