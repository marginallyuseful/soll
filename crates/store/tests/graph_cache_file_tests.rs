use soll_store::types::{CachedGraphEdge, GraphCacheFile};

fn edge(from_idx: u32, to_idx: u32, raw_specifier: Option<&str>) -> CachedGraphEdge {
    CachedGraphEdge {
        from_idx,
        to_idx,
        kind: "Resolved".to_owned(),
        is_type_only: false,
        symbols: Vec::new(),
        is_wildcard: false,
        raw_specifier: raw_specifier.map(str::to_owned),
    }
}

fn graph_cache_with_edges(edges: Vec<CachedGraphEdge>) -> GraphCacheFile {
    GraphCacheFile {
        invalidation_key: [7; 8],
        strings: vec!["src/a.ts".to_owned(), "tsconfig.json".to_owned()],
        nodes: Vec::new(),
        edges,
        forward: vec![(0, vec![0])],
        reverse: vec![(1, vec![0])],
        external_nodes: Vec::new(),
        external_imported_by: Vec::new(),
        diagnostics: Vec::new(),
    }
}

fn round_trip(original: &GraphCacheFile) -> Result<GraphCacheFile, postcard::Error> {
    let bytes = postcard::to_allocvec(original).expect("serialization should succeed");
    postcard::from_bytes(&bytes)
}

#[test]
fn postcard_round_trip_keeps_an_edge_without_raw_specifier() {
    let original = graph_cache_with_edges(vec![edge(0, 1, None)]);

    let restored = round_trip(&original).expect("edge without raw_specifier should decode");

    assert_eq!(restored, original);
}

#[test]
fn postcard_round_trip_keeps_edges_with_and_without_raw_specifier() {
    let original = graph_cache_with_edges(vec![
        edge(0, 1, Some("./b")),
        edge(0, 1, None),
        edge(1, 0, Some("@/utils")),
    ]);

    let restored = round_trip(&original).expect("mixed edges should decode");

    assert_eq!(restored, original);
}
