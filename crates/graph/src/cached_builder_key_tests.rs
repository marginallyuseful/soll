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
