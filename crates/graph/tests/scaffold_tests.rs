use filescope_graph::{
    AffectedSet, AffectedTestCase, ContentHash, FileEdge, FileNode, GraphBuilder, ImportGraph,
};

#[test]
fn graph_scaffold_import_graph_reexported() {
    // ImportGraph is accessible from the crate root
    let graph = ImportGraph::new();
    assert_eq!(graph.node_count(), 0);
}

#[test]
fn graph_scaffold_file_node_reexported() {
    // FileNode is accessible via types re-export
    let _node: Option<FileNode> = None;
}

#[test]
fn graph_scaffold_file_edge_reexported() {
    let _edge: Option<FileEdge> = None;
}

#[test]
fn graph_scaffold_content_hash_reexported() {
    let _hash: Option<ContentHash> = None;
}

#[test]
fn graph_scaffold_graph_builder_reexported() {
    let _builder: Option<GraphBuilder> = None;
}

#[test]
fn graph_scaffold_affected_set_reexported() {
    let _set: Option<AffectedSet> = None;
}

#[test]
fn graph_scaffold_affected_test_case_reexported() {
    let _case: Option<AffectedTestCase> = None;
}
