//! Built-in Bun plugin.
//!
//! Wraps `BunConfigCollector`, `BunMockCollector`, and `BunConfigReducer`
//! behind the [`Plugin`] trait so they can be registered, configured, and
//! feature-toggled through the plugin system.

use std::collections::HashSet;

use soll_facts::custom::bun_config::BunConfigCollector;
use soll_facts::custom::bun_mock::BunMockCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::bun_config::BunConfigReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// Bun framework plugin.
///
/// Contributes mock-detection (adds no edge and removes no edge for
/// `mock.module`) and config-resolution (wires `bunfig.toml` into the
/// import graph so config changes invalidate the right tests).
///
/// Both features are enabled by default. Disabling "mock-detection" removes
/// `BunMockCollector`; disabling "config-resolution" removes both
/// `BunConfigCollector` and `BunConfigReducer`.
#[derive(Debug)]
pub struct BunPlugin;

impl Plugin for BunPlugin {
    fn name(&self) -> &str {
        "bun"
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "mock-detection".to_string(),
                description: "Keep the static edge of a module that mock.module names".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "config-resolution".to_string(),
                description: "Wire bunfig.toml into the import graph".to_string(),
                default_enabled: true,
            },
        ]
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("config-resolution") {
            collectors.push(Box::new(BunConfigCollector::new()));
        }
        if enabled.contains("mock-detection") {
            collectors.push(Box::new(BunMockCollector::new()));
        }
        collectors
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        let mut reducers: Vec<Box<dyn GraphReducer>> = Vec::new();
        if enabled.contains("config-resolution") {
            reducers.push(Box::new(BunConfigReducer::new()));
        }
        reducers
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_returns_bun() {
        assert_eq!(BunPlugin.name(), "bun");
    }

    #[test]
    fn features_returns_expected_defaults() {
        let features = BunPlugin.features();
        assert_eq!(features.len(), 2);

        let mock = features
            .iter()
            .find(|f| f.name == "mock-detection")
            .unwrap();
        assert!(mock.default_enabled);

        let config = features
            .iter()
            .find(|f| f.name == "config-resolution")
            .unwrap();
        assert!(config.default_enabled);
    }

    #[test]
    fn all_features_enabled_returns_expected_counts() {
        let enabled: HashSet<String> = ["mock-detection", "config-resolution"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        assert_eq!(BunPlugin.fact_collectors(&enabled).len(), 1);
        assert_eq!(BunPlugin.specifier_reducers(&enabled).len(), 0);
        assert_eq!(BunPlugin.graph_reducers(&enabled).len(), 1);
        assert_eq!(BunPlugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn mock_detection_adds_no_collector() {
        let with: HashSet<String> = ["mock-detection", "config-resolution"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let without: HashSet<String> = ["config-resolution"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        assert_eq!(
            BunPlugin.fact_collectors(&with).len(),
            BunPlugin.fact_collectors(&without).len()
        );
    }

    #[test]
    fn disabling_config_resolution_excludes_config_collector_and_reducer() {
        let enabled: HashSet<String> = ["mock-detection"].iter().map(|s| s.to_string()).collect();

        assert_eq!(BunPlugin.fact_collectors(&enabled).len(), 0);
        assert_eq!(BunPlugin.graph_reducers(&enabled).len(), 0);
    }
}
