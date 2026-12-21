//! Integration tests for the plugin API surface: `enable` constructor option,
//! `add_node` with annotations, `add_edge` with plugin scope, and `commit`.
//!
//! Tests exercise [`SollInner`] directly because the NAPI wrapper (`Soll`) is
//! gated with `#[cfg(not(test))]`. Plugin mutation tracking lives on the NAPI
//! class, so commit logic is tested via [`SollInner::commit_plugin`] and the
//! free-standing merge helper.

use std::collections::HashMap;

use soll_core::annotations::TypeTag;
use soll_core::config::SollConfig;
use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};
use soll_store::plugin_store::{
    PluginEdge, PluginNode, PluginSnapshot, PLUGIN_STORE_SCHEMA_VERSION,
};

/// Builds a [`SollInner`] from in-memory files with the given config.
fn build_with_config(fs: &MemoryFs, root: &str, files: &[&str], config: SollConfig) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: Some(config),
    };
    let (inner, _result) = SollInner::build(input, fs).expect("the graph builds");
    inner
}

/// Builds a [`SollInner`] with default config.
fn build(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
    build_with_config(fs, root, files, SollConfig::default())
}

// ── enable_sets_provisions ──────────────────────────────────────────────────

#[test]
fn enable_sets_provisions() {
    let mut config = SollConfig::core_only();
    assert!(!config.analysis.bundler);
    assert!(!config.analysis.browser_test);

    // Simulate what the NAPI constructor does with `enable`.
    config.enable_provision("bundler").unwrap();
    config.enable_provision("browser-test").unwrap();

    assert!(config.analysis.bundler);
    assert!(config.analysis.browser_test);

    // Verify that the config is usable in a graph build.
    let fs = MemoryFs::new();
    let _inner = build_with_config(&fs, "project", &[], config);
}

#[test]
fn enable_rejects_unknown_provision() {
    let mut config = SollConfig::core_only();
    let result = config.enable_provision("nonexistent");
    assert!(result.is_err());
    assert!(result.unwrap_err().contains("unknown provision"));
}

// ── add_node_creates_node_with_annotations ──────────────────────────────────

#[test]
fn add_node_creates_node_with_annotations() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/app.ts", "export const app = {};");

    let mut inner = build(&fs, "project", &["project/src/app.ts"]);

    let mut annotations = HashMap::new();
    annotations.insert("test-runner".to_string(), "playwright".to_string());
    annotations.insert("suite".to_string(), "e2e".to_string());

    inner.add_node_with_annotations("e2e/checkout.spec.ts", Some(&annotations));

    // Verify node exists in graph.
    let files = inner.get_files();
    assert!(
        files.contains(&"e2e/checkout.spec.ts".to_string()),
        "node should exist in graph; got: {files:?}"
    );

    // Verify annotations are present.
    let affected = inner.get_affected_files(
        &["e2e/checkout.spec.ts".to_string()],
        soll_graph::SelectionTask::default(),
    );
    let node = affected
        .affected_files
        .iter()
        .find(|f| f.path == "e2e/checkout.spec.ts")
        .expect("node should be in affected set");

    let ann_keys: Vec<&str> = node.annotations.iter().map(|a| a.key.as_str()).collect();
    assert!(
        ann_keys.contains(&"test-runner"),
        "should have test-runner annotation; got: {ann_keys:?}"
    );
    assert!(
        ann_keys.contains(&"suite"),
        "should have suite annotation; got: {ann_keys:?}"
    );
}

#[test]
fn add_node_without_annotations() {
    let fs = MemoryFs::new();
    let mut inner = build(&fs, "project", &[]);

    inner.add_node_with_annotations("src/new-file.ts", None);

    let files = inner.get_files();
    assert!(
        files.contains(&"src/new-file.ts".to_string()),
        "node should exist in graph; got: {files:?}"
    );
}

#[test]
fn add_node_annotation_values_deserialize_correctly() {
    let fs = MemoryFs::new();
    let mut inner = build(&fs, "project", &[]);

    let mut annotations = HashMap::new();
    annotations.insert("label".to_string(), "hello-world".to_string());

    inner.add_node_with_annotations("src/labeled.ts", Some(&annotations));

    // Access the graph node directly and deserialize the annotation.
    let result = inner.get_affected_files(
        &["src/labeled.ts".to_string()],
        soll_graph::SelectionTask::default(),
    );
    let node = result
        .affected_files
        .iter()
        .find(|f| f.path == "src/labeled.ts")
        .expect("node should exist");

    let label_ann = node
        .annotations
        .iter()
        .find(|a| a.key == "label")
        .expect("label annotation should exist");

    // The value should have TypeTag::String (0x02) prefix + postcard-encoded string.
    assert_eq!(
        label_ann.value[0],
        TypeTag::String as u8,
        "first byte should be TypeTag::String discriminant"
    );

    // Verify round-trip: deserialize the postcard payload after the tag byte.
    let deserialized: String =
        postcard::from_bytes(&label_ann.value[1..]).expect("should deserialize as String");
    assert_eq!(deserialized, "hello-world");
}

// ── add_edge_with_plugin_tracks_mutation ─────────────────────────────────────

#[test]
fn add_edge_creates_graph_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/cart.ts", "export const cart = {};");
    fs.add_file(
        "project/e2e/checkout.spec.ts",
        "test('checkout', () => {});",
    );

    let mut inner = build(
        &fs,
        "project",
        &["project/src/cart.ts", "project/e2e/checkout.spec.ts"],
    );

    inner.add_edge("e2e/checkout.spec.ts", "src/cart.ts");

    // Changing cart.ts should affect the test.
    let result = inner.get_affected_files(
        &["src/cart.ts".to_string()],
        soll_graph::SelectionTask::default(),
    );
    let affected_paths: Vec<&str> = result
        .affected_files
        .iter()
        .map(|f| f.path.as_str())
        .collect();

    assert!(
        affected_paths.contains(&"e2e/checkout.spec.ts"),
        "test should be affected via edge; got: {affected_paths:?}"
    );
}

// ── commit_writes_snapshot ──────────────────────────────────────────────────

#[test]
fn commit_writes_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    // Initialize a minimal git dir so plugin_store can find the store path.
    std::fs::create_dir_all(root.join(".git")).unwrap();

    let mut fs = MemoryFs::new();
    let root_str = root.to_str().unwrap();
    fs.add_file(&format!("{root_str}/src/app.ts"), "export const app = {};");

    let inner = build(&fs, root_str, &[&format!("{root_str}/src/app.ts")]);

    let snapshot = PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: vec![PluginNode {
            path: "e2e/test.spec.ts".to_string(),
            annotations: vec![],
        }],
        edges: vec![PluginEdge {
            from: "e2e/test.spec.ts".to_string(),
            to: "dist/chunk-abc.js".to_string(),
        }],
    };

    inner.commit_plugin("my-plugin", &snapshot).unwrap();

    // Read back and verify.
    let loaded = soll_store::plugin_store::read_snapshot(root, "my-plugin")
        .unwrap()
        .expect("snapshot should exist after commit");

    assert_eq!(loaded.nodes.len(), 1);
    assert_eq!(loaded.nodes[0].path, "e2e/test.spec.ts");
    assert_eq!(loaded.edges.len(), 1);
    assert_eq!(loaded.edges[0].from, "e2e/test.spec.ts");
    assert_eq!(loaded.edges[0].to, "dist/chunk-abc.js");
}

// ── commit_browser_test_merges ──────────────────────────────────────────────

#[test]
fn commit_browser_test_merges_edges() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();

    let mut fs = MemoryFs::new();
    let root_str = root.to_str().unwrap();
    fs.add_file(&format!("{root_str}/src/app.ts"), "export const app = {};");

    let inner = build(&fs, root_str, &[&format!("{root_str}/src/app.ts")]);

    // First commit: two edges.
    let snapshot1 = PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: vec![],
        edges: vec![
            PluginEdge {
                from: "e2e/a.spec.ts".to_string(),
                to: "dist/chunk-1.js".to_string(),
            },
            PluginEdge {
                from: "e2e/b.spec.ts".to_string(),
                to: "dist/chunk-2.js".to_string(),
            },
        ],
    };
    inner.commit_plugin("browser-test", &snapshot1).unwrap();

    // Second commit: overwrites the (a, chunk-1) edge (same key), adds new edge for c.
    let snapshot2 = PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: vec![],
        edges: vec![
            PluginEdge {
                from: "e2e/a.spec.ts".to_string(),
                to: "dist/chunk-1.js".to_string(),
            },
            PluginEdge {
                from: "e2e/c.spec.ts".to_string(),
                to: "dist/chunk-3.js".to_string(),
            },
        ],
    };
    inner.commit_plugin("browser-test", &snapshot2).unwrap();

    // Read back merged result.
    let loaded = soll_store::plugin_store::read_snapshot(root, "browser-test")
        .unwrap()
        .expect("snapshot should exist after commit");

    // Should have 3 edges: (a, chunk-1) overwritten, (b, chunk-2) preserved, (c, chunk-3) added.
    assert_eq!(
        loaded.edges.len(),
        3,
        "should have 3 edges after merge; got: {:?}",
        loaded.edges
    );

    let edge_map: HashMap<(&str, &str), &PluginEdge> = loaded
        .edges
        .iter()
        .map(|e| ((e.from.as_str(), e.to.as_str()), e))
        .collect();

    // a.spec.ts -> chunk-1.js preserved (overwritten by same key from second commit).
    assert!(
        edge_map.contains_key(&("e2e/a.spec.ts", "dist/chunk-1.js")),
        "a.spec.ts -> chunk-1.js edge should exist"
    );
    // b.spec.ts should be preserved from first commit.
    assert!(
        edge_map.contains_key(&("e2e/b.spec.ts", "dist/chunk-2.js")),
        "b.spec.ts edge should be preserved"
    );
    // c.spec.ts should be added from second commit.
    assert!(
        edge_map.contains_key(&("e2e/c.spec.ts", "dist/chunk-3.js")),
        "c.spec.ts edge should be added"
    );
}

#[test]
fn commit_browser_test_merges_nodes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".git")).unwrap();

    let mut fs = MemoryFs::new();
    let root_str = root.to_str().unwrap();
    fs.add_file(&format!("{root_str}/src/app.ts"), "export const app = {};");

    let inner = build(&fs, root_str, &[&format!("{root_str}/src/app.ts")]);

    // First commit with one node.
    let snapshot1 = PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: vec![PluginNode {
            path: "e2e/a.spec.ts".to_string(),
            annotations: vec![],
        }],
        edges: vec![],
    };
    inner.commit_plugin("browser-test", &snapshot1).unwrap();

    // Second commit with a different node.
    let snapshot2 = PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: vec![PluginNode {
            path: "e2e/b.spec.ts".to_string(),
            annotations: vec![],
        }],
        edges: vec![],
    };
    inner.commit_plugin("browser-test", &snapshot2).unwrap();

    let loaded = soll_store::plugin_store::read_snapshot(root, "browser-test")
        .unwrap()
        .expect("snapshot should exist");

    let node_paths: Vec<&str> = loaded.nodes.iter().map(|n| n.path.as_str()).collect();
    assert!(
        node_paths.contains(&"e2e/a.spec.ts"),
        "first node should be preserved"
    );
    assert!(
        node_paths.contains(&"e2e/b.spec.ts"),
        "second node should be added"
    );
}
