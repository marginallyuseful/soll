//! Built-in Jest plugin.
//!
//! Wraps `JestMockCollector`, `JestConfigCollector`, and `JestConfigReducer`
//! behind the [`Plugin`] trait so they can be registered, configured, and
//! feature-toggled through the plugin system instead of being hard-wired into
//! the pipeline.

use std::collections::HashSet;

use soll_facts::custom::jest_config::JestConfigCollector;
use soll_facts::custom::jest_mock::JestMockCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::jest_config::JestConfigReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// Jest framework plugin.
///
/// Contributes mock-detection (severs/preserves edges based on `jest.mock` /
/// `jest.requireActual`) and config-resolution (wires `jest.config.*` into the
/// import graph so config changes invalidate the right tests).
///
/// Both features are enabled by default. Disabling "mock-detection" removes
/// `JestMockCollector`; disabling "config-resolution" removes both
/// `JestConfigCollector` and `JestConfigReducer`.
#[derive(Debug)]
pub struct JestPlugin;

impl Plugin for JestPlugin {
    fn name(&self) -> &str {
        "jest"
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "mock-detection".to_string(),
                description: "Detect jest.mock/unmock/requireActual calls".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "config-resolution".to_string(),
                description: "Wire jest.config.* into the import graph".to_string(),
                default_enabled: true,
            },
        ]
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("mock-detection") {
            collectors.push(Box::new(JestMockCollector::new()));
        }
        if enabled.contains("config-resolution") {
            collectors.push(Box::new(JestConfigCollector::new()));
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
            reducers.push(Box::new(JestConfigReducer::new()));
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
    fn name_returns_jest() {
        assert_eq!(JestPlugin.name(), "jest");
    }

    #[test]
    fn features_returns_expected_defaults() {
        let features = JestPlugin.features();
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

        assert_eq!(JestPlugin.fact_collectors(&enabled).len(), 2);
        assert_eq!(JestPlugin.specifier_reducers(&enabled).len(), 0);
        assert_eq!(JestPlugin.graph_reducers(&enabled).len(), 1);
        assert_eq!(JestPlugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn disabling_mock_detection_excludes_mock_collector() {
        let enabled: HashSet<String> = ["config-resolution"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        // Only JestConfigCollector remains.
        assert_eq!(JestPlugin.fact_collectors(&enabled).len(), 1);
    }

    #[test]
    fn disabling_config_resolution_excludes_config_collector_and_reducer() {
        let enabled: HashSet<String> = ["mock-detection"].iter().map(|s| s.to_string()).collect();

        // Only JestMockCollector remains.
        assert_eq!(JestPlugin.fact_collectors(&enabled).len(), 1);
        // No graph reducers.
        assert_eq!(JestPlugin.graph_reducers(&enabled).len(), 0);
    }
}
