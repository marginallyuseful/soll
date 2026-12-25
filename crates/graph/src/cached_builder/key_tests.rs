use std::path::Path;

use rustc_hash::FxHashSet;
use soll_core::config::SollConfig;

use super::{graph_invalidation_key, manifest_config_hash};
use crate::compose::{compose_pipeline, PluginReducers};

fn graph_key(config: &SollConfig, source_hash: &str) -> [u8; 8] {
    let file_set: FxHashSet<String> = ["src/a.ts".to_owned()].into_iter().collect();
    let pipeline = compose_pipeline(config, PluginReducers::empty());
    graph_invalidation_key(
        &file_set,
        config,
        &pipeline,
        Some("0123456789abcdef"),
        Some(source_hash),
        Path::new("/nonexistent"),
        0,
    )
}

#[test]
fn the_graph_key_differs_for_two_source_hashes() {
    let config = SollConfig::default();

    assert_ne!(
        graph_key(&config, "soll build one"),
        graph_key(&config, "soll build two")
    );
}

#[test]
fn the_graph_key_ignores_the_source_hash_without_source_versioning() {
    let mut config = SollConfig::default();
    config.cache.source_versioned = false;

    assert_eq!(
        graph_key(&config, "soll build one"),
        graph_key(&config, "soll build two")
    );
}

#[test]
fn the_manifest_config_hash_differs_for_two_source_hashes() {
    let config = SollConfig::default();

    assert_ne!(
        manifest_config_hash(&config, Some("soll build one")),
        manifest_config_hash(&config, Some("soll build two"))
    );
}

#[test]
fn the_manifest_config_hash_ignores_the_source_hash_without_source_versioning() {
    let mut config = SollConfig::default();
    config.cache.source_versioned = false;

    assert_eq!(
        manifest_config_hash(&config, Some("soll build one")),
        manifest_config_hash(&config, Some("soll build two"))
    );
}

fn browser_test_graph_key(
    root: &Path,
    snapshot: &soll_store::plugin_store::PluginSnapshot,
) -> [u8; 8] {
    soll_store::plugin_store::write_snapshot(root, "browser-test", snapshot).expect("write");
    let mut config = SollConfig::default();
    config.analysis.browser_test = true;
    let file_set: FxHashSet<String> = ["src/a.ts".to_owned()].into_iter().collect();
    let pipeline = compose_pipeline(&config, PluginReducers::empty());
    graph_invalidation_key(
        &file_set,
        &config,
        &pipeline,
        Some("0123456789abcdef"),
        None,
        root,
        0,
    )
}

fn browser_test_snapshot(indexes: &[usize]) -> soll_store::plugin_store::PluginSnapshot {
    use soll_store::plugin_store::{PluginEdge, PluginNode, PLUGIN_STORE_SCHEMA_VERSION};
    soll_store::plugin_store::PluginSnapshot {
        schema_version: PLUGIN_STORE_SCHEMA_VERSION,
        nodes: indexes
            .iter()
            .map(|i| PluginNode {
                path: format!("tests/e2e/spec-{i:03}.ts"),
                annotations: Vec::new(),
            })
            .collect(),
        edges: indexes
            .iter()
            .map(|i| PluginEdge {
                from: format!("tests/e2e/spec-{i:03}.ts"),
                to: format!("src/page-{i:03}.tsx"),
            })
            .collect(),
    }
}

#[test]
fn the_graph_key_is_equal_for_two_browser_test_merges_in_different_orders() {
    let forward: Vec<usize> = (0..64).collect();
    let backward: Vec<usize> = (0..64).rev().collect();
    let first_root = tempfile::tempdir().expect("tempdir");
    let second_root = tempfile::tempdir().expect("tempdir");

    let first = soll_store::plugin_store::merge_snapshots(
        Some(browser_test_snapshot(&forward)),
        &browser_test_snapshot(&forward),
    );
    let second = soll_store::plugin_store::merge_snapshots(
        Some(browser_test_snapshot(&backward)),
        &browser_test_snapshot(&backward),
    );

    assert_eq!(
        browser_test_graph_key(first_root.path(), &first),
        browser_test_graph_key(second_root.path(), &second)
    );
}
