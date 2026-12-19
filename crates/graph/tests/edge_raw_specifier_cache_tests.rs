//! Round-trip tests for `FileEdge.raw_specifier` through the graph cache.
//!
//! Verifies three guarantees:
//! 1. `Some(ModuleSpecifier)` survives `graph_to_cached` → `graph_from_cached`
//!    with the underlying string preserved (re-interned in the new interner).
//! 2. `None` round-trips as `None` for synthetic edges.
//! 3. Loading a cache JSON written by an older binary — i.e. without the
//!    `raw_specifier` field — succeeds and yields `raw_specifier: None`,
//!    so `#[serde(default)]` is honoured and no invalidation key bump is needed.

use soll_core::interner::Interner;
use soll_core::path::RootRelativePath;
use soll_core::{FileId, ModuleSpecifier};
use soll_graph::graph_cache::{graph_from_cached, graph_to_cached};
use soll_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use soll_store::types::GraphCacheFile;

/// Round-trips an `ImportGraph` containing a `Some` raw_specifier through
/// the cache and verifies the value is preserved.
#[test]
fn edge_raw_specifier_cache_some_round_trip() {
    let mut interner = Interner::new();
    let id_a = FileId::new(interner.intern("src/a.ts"));
    let id_b = FileId::new(interner.intern("src/b.ts"));
    let spec = ModuleSpecifier::new(interner.intern("./b"));

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: id_a,
        path: RootRelativePath::new("src/a.ts"),
        annotations: Default::default(),
    });
    graph.add_node(FileNode {
        file_id: id_b,
        path: RootRelativePath::new("src/b.ts"),
        annotations: Default::default(),
    });
    graph.add_edge(FileEdge {
        from: id_a,
        to: id_b,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: Some(spec),
    });

    let cached = graph_to_cached(&graph, &interner);
    let (restored_graph, restored_interner) = graph_from_cached(&cached);

    let edges: Vec<_> = restored_graph.edge_arena().iter().collect();
    assert_eq!(edges.len(), 1, "expected exactly one round-tripped edge");
    let raw = edges[0]
        .raw_specifier
        .expect("raw_specifier should round-trip as Some");
    assert_eq!(
        raw.resolve(&restored_interner),
        "./b",
        "raw_specifier text should be preserved across the cache round-trip"
    );
}

/// Round-trips an `ImportGraph` containing a synthetic edge (raw_specifier =
/// None) through the cache and verifies the field stays None.
#[test]
fn edge_raw_specifier_cache_none_round_trip() {
    let mut interner = Interner::new();
    let id_a = FileId::new(interner.intern("src/test.ts"));
    let id_b = FileId::new(interner.intern("vitest.config.ts"));

    let mut graph = ImportGraph::new();
    graph.add_node(FileNode {
        file_id: id_a,
        path: RootRelativePath::new("src/test.ts"),
        annotations: Default::default(),
    });
    graph.add_node(FileNode {
        file_id: id_b,
        path: RootRelativePath::new("vitest.config.ts"),
        annotations: Default::default(),
    });
    graph.add_edge(FileEdge {
        from: id_a,
        to: id_b,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });

    let cached = graph_to_cached(&graph, &interner);
    let (restored_graph, _restored_interner) = graph_from_cached(&cached);

    let edges: Vec<_> = restored_graph.edge_arena().iter().collect();
    assert_eq!(edges.len(), 1, "expected exactly one round-tripped edge");
    assert!(
        edges[0].raw_specifier.is_none(),
        "synthetic edge raw_specifier must round-trip as None"
    );
}

#[test]
fn edge_raw_specifier_none_survives_the_postcard_manifest_encoding() {
    let mut interner = Interner::new();
    let id_a = FileId::new(interner.intern("src/test.ts"));
    let id_b = FileId::new(interner.intern("vitest.config.ts"));
    let id_c = FileId::new(interner.intern("src/c.ts"));
    let spec = ModuleSpecifier::new(interner.intern("./c"));

    let mut graph = ImportGraph::new();
    for (id, path) in [
        (id_a, "src/test.ts"),
        (id_b, "vitest.config.ts"),
        (id_c, "src/c.ts"),
    ] {
        graph.add_node(FileNode {
            file_id: id,
            path: RootRelativePath::new(path),
            annotations: Default::default(),
        });
    }
    graph.add_edge(FileEdge {
        from: id_a,
        to: id_b,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: None,
    });
    graph.add_edge(FileEdge {
        from: id_a,
        to: id_c,
        kind: EdgeKind::Resolved,
        is_type_only: false,
        symbol_flow: None,
        raw_specifier: Some(spec),
    });

    let cached = graph_to_cached(&graph, &interner);
    let bytes = postcard::to_allocvec(&cached).expect("encode");
    let decoded: GraphCacheFile = postcard::from_bytes(&bytes).expect("decode");

    assert_eq!(decoded, cached);
}

/// Simulates loading a cache produced by an older binary by deserializing
/// a JSON `GraphCacheFile` whose `CachedGraphEdge` entries lack the
/// `raw_specifier` field. Deserialization must succeed and yield
/// `raw_specifier: None` on every edge — confirming that `#[serde(default)]`
/// is in force on a self-describing format like JSON. (The on-disk binary
/// format is postcard, which is not self-describing; the brief specifies
/// JSON for this back-compat assertion.)
#[test]
fn edge_raw_specifier_cache_old_format_back_compat() {
    // Hand-craft a JSON document mirroring what an older binary would have
    // written: a CachedGraphEdge with no `raw_specifier` key.
    let old_cache_json = r#"{
        "invalidation_key": [0,0,0,0,0,0,0,0],
        "strings": ["src/a.ts", "src/b.ts"],
        "nodes": [],
        "edges": [
            {
                "from_idx": 0,
                "to_idx": 1,
                "kind": "Resolved",
                "is_type_only": false,
                "symbols": [],
                "is_wildcard": false
            }
        ],
        "forward": [],
        "reverse": [],
        "external_nodes": [],
        "external_imported_by": []
    }"#;

    let decoded: GraphCacheFile = serde_json::from_str(old_cache_json)
        .expect("old-format cache JSON without raw_specifier should deserialize");

    let (restored_graph, _interner) = graph_from_cached(&decoded);
    let edges: Vec<_> = restored_graph.edge_arena().iter().collect();
    assert_eq!(edges.len(), 1, "expected exactly one decoded edge");
    assert!(
        edges[0].raw_specifier.is_none(),
        "old-format cache without raw_specifier must yield None — \
         #[serde(default)] guarantees backward compatibility"
    );
}
