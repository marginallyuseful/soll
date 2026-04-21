//! Integration tests for `CloudflarePlugin`.
//!
//! Validates that the plugin correctly maps feature flags to the expected
//! set of fact collectors, specifier reducers, and graph reducers.

use std::collections::HashSet;

use soll_plugin::builtins::cloudflare::CloudflarePlugin;
use soll_plugin::traits::{Plugin, ReducerPhase};

#[test]
fn name_returns_cloudflare() {
    assert_eq!(CloudflarePlugin.name(), "cloudflare");
}

#[test]
fn features_returns_three_entries_with_correct_names() {
    let features = CloudflarePlugin.features();
    assert_eq!(features.len(), 3);

    let names: Vec<&str> = features.iter().map(|f| f.name.as_str()).collect();
    assert!(names.contains(&"config-resolution"));
    assert!(names.contains(&"miniflare-detection"));
    assert!(names.contains(&"specifier-resolution"));

    for feat in &features {
        assert!(
            feat.default_enabled,
            "feature '{}' should be enabled by default",
            feat.name
        );
    }
}

#[test]
fn all_features_enabled_returns_two_fact_collectors() {
    let enabled = all_features();
    // WranglerConfigCollector + MiniflareWorkerRefCollector = 2
    assert_eq!(CloudflarePlugin.fact_collectors(&enabled).len(), 2);
}

#[test]
fn all_features_enabled_returns_one_specifier_reducer_with_early_phase() {
    let enabled = all_features();
    let reducers = CloudflarePlugin.specifier_reducers(&enabled);
    assert_eq!(reducers.len(), 1);
    assert_eq!(reducers[0].0, ReducerPhase::Early);
}

#[test]
fn all_features_enabled_returns_one_graph_reducer() {
    let enabled = all_features();
    assert_eq!(CloudflarePlugin.graph_reducers(&enabled).len(), 1);
}

#[test]
fn enrichment_reducers_always_empty() {
    let enabled = all_features();
    assert_eq!(CloudflarePlugin.enrichment_reducers(&enabled).len(), 0);

    let empty: HashSet<String> = HashSet::new();
    assert_eq!(CloudflarePlugin.enrichment_reducers(&empty).len(), 0);
}

#[test]
fn disabling_config_resolution_excludes_wrangler_config_collector() {
    let enabled: HashSet<String> = ["miniflare-detection", "specifier-resolution"]
        .iter()
        .map(|s| s.to_string())
        .collect();

    // Only MiniflareWorkerRefCollector remains.
    assert_eq!(CloudflarePlugin.fact_collectors(&enabled).len(), 1);
}

#[test]
fn disabling_miniflare_detection_excludes_miniflare_collector_and_graph_reducer() {
    let enabled: HashSet<String> = ["config-resolution", "specifier-resolution"]
        .iter()
        .map(|s| s.to_string())
        .collect();

    // Only WranglerConfigCollector remains.
    assert_eq!(CloudflarePlugin.fact_collectors(&enabled).len(), 1);
    // No graph reducers.
    assert_eq!(CloudflarePlugin.graph_reducers(&enabled).len(), 0);
}

#[test]
fn disabling_specifier_resolution_excludes_wrangler_config_reducer() {
    let enabled: HashSet<String> = ["config-resolution", "miniflare-detection"]
        .iter()
        .map(|s| s.to_string())
        .collect();

    assert_eq!(CloudflarePlugin.specifier_reducers(&enabled).len(), 0);
}

/// Helper: returns all three feature names as a `HashSet`.
fn all_features() -> HashSet<String> {
    [
        "config-resolution",
        "miniflare-detection",
        "specifier-resolution",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}
