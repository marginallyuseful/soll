use soll_store::plugin_store::{
    merge_snapshots, serialize_snapshot, PluginEdge, PluginNode, PluginSnapshot,
    PLUGIN_STORE_SCHEMA_VERSION,
};

const COUNT: usize = 64;

fn node(index: usize) -> PluginNode {
    PluginNode {
        path: format!("tests/e2e/spec-{index:03}.ts"),
        annotations: Vec::new(),
    }
}

fn edge(index: usize) -> PluginEdge {
    PluginEdge {
        from: format!("tests/e2e/spec-{index:03}.ts"),
        to: format!("src/page-{index:03}.tsx"),
    }
}

fn snapshot(indexes: &[usize]) -> PluginSnapshot {
    PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: indexes.iter().copied().map(node).collect(),
        edges: indexes.iter().copied().map(edge).collect(),
    }
}

fn assert_same_bytes(first: &PluginSnapshot, second: &PluginSnapshot) {
    assert!(
        bytes(first) == bytes(second),
        "the snapshot bytes differ between two merges of the same content"
    );
}

fn forward() -> Vec<usize> {
    (0..COUNT).collect()
}

fn backward() -> Vec<usize> {
    (0..COUNT).rev().collect()
}

fn bytes(snapshot: &PluginSnapshot) -> Vec<u8> {
    serialize_snapshot(snapshot).expect("serialize")
}

#[test]
fn merge_gives_the_same_bytes_for_two_insertion_orders() {
    let (first_old, first_new) = (snapshot(&forward()), snapshot(&forward()));
    let (second_old, second_new) = (snapshot(&backward()), snapshot(&backward()));

    let first = merge_snapshots(Some(first_old), &first_new);
    let second = merge_snapshots(Some(second_old), &second_new);

    assert_same_bytes(&first, &second);
}

#[test]
fn merge_gives_the_same_bytes_for_one_input_merged_twice() {
    let old = snapshot(&forward());
    let new = snapshot(&backward());

    let first = merge_snapshots(Some(old.clone()), &new);
    let second = merge_snapshots(Some(old), &new);

    assert_same_bytes(&first, &second);
}

#[test]
fn merge_without_an_existing_snapshot_gives_the_same_bytes_for_two_input_orders() {
    let first = merge_snapshots(None, &snapshot(&forward()));
    let second = merge_snapshots(None, &snapshot(&backward()));

    assert_same_bytes(&first, &second);
}

#[test]
fn merge_sorts_nodes_by_path_and_edges_by_from_then_to() {
    let mut new = snapshot(&backward());
    new.edges.push(PluginEdge {
        from: "tests/e2e/spec-000.ts".to_owned(),
        to: "src/a-first.tsx".to_owned(),
    });

    let merged = merge_snapshots(Some(snapshot(&forward())), &new);

    let paths: Vec<&str> = merged.nodes.iter().map(|n| n.path.as_str()).collect();
    let mut sorted_paths = paths.clone();
    sorted_paths.sort_unstable();
    assert_eq!(paths, sorted_paths);
    let pairs: Vec<(&str, &str)> = merged
        .edges
        .iter()
        .map(|e| (e.from.as_str(), e.to.as_str()))
        .collect();
    let mut sorted_pairs = pairs.clone();
    sorted_pairs.sort_unstable();
    assert_eq!(pairs, sorted_pairs);
    assert_eq!(pairs.len(), COUNT + 1);
}

#[test]
fn merge_replaces_an_old_node_with_the_new_node_of_the_same_path() {
    let mut old = snapshot(&[1, 2]);
    old.nodes[0].annotations = Vec::new();
    let mut new = snapshot(&[2]);
    new.nodes[0].annotations = vec![soll_store::types::CachedAnnotation {
        key: "k".to_owned(),
        value: vec![1],
    }];

    let merged = merge_snapshots(Some(old), &new);

    assert_eq!(merged.nodes.len(), 2);
    let replaced = merged
        .nodes
        .iter()
        .find(|n| n.path == new.nodes[0].path)
        .expect("node");
    assert_eq!(replaced.annotations.len(), 1);
}

fn annotated_node(order: &[usize]) -> PluginNode {
    PluginNode {
        path: "tests/e2e/spec-000.ts".to_owned(),
        annotations: order
            .iter()
            .map(|i| soll_store::types::CachedAnnotation {
                key: format!("key-{i:02}"),
                value: vec![*i as u8],
            })
            .collect(),
    }
}

#[test]
fn merge_gives_the_same_bytes_for_two_annotation_orders_of_one_node() {
    let mut first = snapshot(&[]);
    first.nodes.push(annotated_node(&forward()));
    let mut second = snapshot(&[]);
    second.nodes.push(annotated_node(&backward()));

    let first = merge_snapshots(None, &first);
    let second = merge_snapshots(Some(snapshot(&[])), &second);

    assert_same_bytes(&first, &second);
}
