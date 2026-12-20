use soll_core::interner::Interner;
use soll_core::path::RootRelativePath;
use soll_core::FileId;
use soll_graph::graph_cache::graph_to_cached;
use soll_graph::types::{EdgeKind, ExternalNode, FileEdge, FileNode, ImportGraph};

const FILES: usize = 48;
const PACKAGES: usize = 16;

fn path(index: usize) -> String {
    format!("src/file-{index:03}.ts")
}

fn build(node_order: &[usize]) -> (ImportGraph, Interner) {
    let mut interner = Interner::new();
    let ids: Vec<FileId> = (0..FILES)
        .map(|i| FileId::new(interner.intern(&path(i))))
        .collect();
    let mut graph = ImportGraph::new();
    for &i in node_order {
        graph.add_node(FileNode {
            file_id: ids[i],
            path: RootRelativePath::new(path(i)),
            annotations: Default::default(),
        });
    }
    for i in 0..FILES - 1 {
        graph.add_edge(FileEdge {
            from: ids[i],
            to: ids[i + 1],
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
    }
    for (p, id) in ids.iter().take(PACKAGES).enumerate() {
        let name = format!("pkg-{p:02}");
        graph.add_external_node(ExternalNode { name: name.clone() });
        graph.add_file_to_external_edge(*id, &name);
    }
    (graph, interner)
}

fn bytes(node_order: &[usize]) -> Vec<u8> {
    let (graph, interner) = build(node_order);
    postcard::to_allocvec(&graph_to_cached(&graph, &interner)).expect("serialize")
}

#[test]
fn graph_to_cached_gives_the_same_bytes_for_one_graph_built_twice() {
    let order: Vec<usize> = (0..FILES).collect();

    assert!(
        bytes(&order) == bytes(&order),
        "bytes differ between two builds"
    );
}

#[test]
fn graph_to_cached_gives_the_same_bytes_for_two_node_insertion_orders() {
    let forward: Vec<usize> = (0..FILES).collect();
    let backward: Vec<usize> = (0..FILES).rev().collect();

    assert!(
        bytes(&forward) == bytes(&backward),
        "bytes differ between two node insertion orders"
    );
}
