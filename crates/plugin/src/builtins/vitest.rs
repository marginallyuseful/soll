//! Built-in Vitest plugin.
//!
//! Wraps `VitestConfigCollector`, `VitestMockCollector`,
//! `VitestInSourceCollector`, `VitestAliasReducer`, and `VitestConfigReducer`
//! behind the [`Plugin`] trait so they can be registered, configured, and
//! feature-toggled through the plugin system.

use std::collections::HashSet;

use soll_facts::custom::traits::FactCollector;
use soll_facts::custom::vitest_config::VitestConfigCollector;
use soll_facts::custom::vitest_in_source::VitestInSourceCollector;
use soll_facts::custom::vitest_mock::VitestMockCollector;
use soll_graph::reducer::builtins::vitest_alias::VitestAliasReducer;
use soll_graph::reducer::builtins::vitest_config::VitestConfigReducer;
use soll_graph::reducer::builtins::vitest_factory_mock::VitestFactoryMockReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// Vitest framework plugin.
///
/// Contributes mock-detection, config-resolution, alias-resolution, and
/// in-source-testing support. All four features are enabled by default.
///
/// - **mock-detection**: `VitestMockCollector` adds an edge to the target of
///   each `vi.mock`/`vi.doMock`/`vi.unmock`/`vi.importActual`/`vi.importMock` call.
/// - **config-resolution**: `VitestConfigCollector` + `VitestConfigReducer`
///   wire `vitest.config.*` and `vitest.workspace.*` into the graph.
/// - **alias-resolution**: `VitestAliasReducer` rewrites bare specifiers using
///   Vitest `resolve.alias` config. Runs in [`ReducerPhase::Late`].
/// - **in-source-testing**: `VitestInSourceCollector` detects
///   `import.meta.vitest` and `@vitest-environment` directives.
#[derive(Debug)]
pub struct VitestPlugin;

impl Plugin for VitestPlugin {
    fn name(&self) -> &str {
        "vitest"
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "mock-detection".to_string(),
                description: "Detect vi.mock/unmock/importActual calls".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "config-resolution".to_string(),
                description: "Wire vitest.config.* and vitest.workspace.* into the import graph"
                    .to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "alias-resolution".to_string(),
                description: "Rewrite specifiers using Vitest resolve.alias config".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "in-source-testing".to_string(),
                description: "Detect import.meta.vitest and @vitest-environment directives"
                    .to_string(),
                default_enabled: true,
            },
        ]
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("config-resolution") {
            collectors.push(Box::new(VitestConfigCollector::new()));
        }
        if enabled.contains("mock-detection") {
            collectors.push(Box::new(VitestMockCollector::new()));
        }
        if enabled.contains("in-source-testing") {
            collectors.push(Box::new(VitestInSourceCollector::new()));
        }
        collectors
    }

    fn specifier_reducers(
        &self,
        enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        let mut reducers = Vec::new();
        if enabled.contains("alias-resolution") {
            reducers.push((
                ReducerPhase::Late,
                Box::new(VitestAliasReducer) as Box<dyn SpecifierReducer>,
            ));
        }
        reducers
    }

    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        let mut reducers: Vec<Box<dyn GraphReducer>> = Vec::new();
        if enabled.contains("config-resolution") {
            reducers.push(Box::new(VitestConfigReducer::new()));
        }
        if enabled.contains("mock-detection") {
            reducers.push(Box::new(VitestFactoryMockReducer::new()));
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
    fn name_returns_vitest() {
        assert_eq!(VitestPlugin.name(), "vitest");
    }

    #[test]
    fn features_returns_expected_defaults() {
        let features = VitestPlugin.features();
        assert_eq!(features.len(), 4);

        for feat in &features {
            assert!(
                feat.default_enabled,
                "feature '{}' should be enabled by default",
                feat.name
            );
        }

        let names: Vec<&str> = features.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"mock-detection"));
        assert!(names.contains(&"config-resolution"));
        assert!(names.contains(&"alias-resolution"));
        assert!(names.contains(&"in-source-testing"));
    }

    #[test]
    fn all_features_enabled_returns_expected_counts() {
        let enabled: HashSet<String> = [
            "mock-detection",
            "config-resolution",
            "alias-resolution",
            "in-source-testing",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        assert_eq!(VitestPlugin.fact_collectors(&enabled).len(), 3);
        assert_eq!(VitestPlugin.specifier_reducers(&enabled).len(), 1);
        assert_eq!(VitestPlugin.graph_reducers(&enabled).len(), 2);
        assert_eq!(VitestPlugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn alias_reducer_uses_late_phase() {
        let enabled: HashSet<String> = ["alias-resolution"].iter().map(|s| s.to_string()).collect();
        let reducers = VitestPlugin.specifier_reducers(&enabled);
        assert_eq!(reducers.len(), 1);
        assert_eq!(reducers[0].0, ReducerPhase::Late);
    }

    #[test]
    fn disabling_mock_detection_excludes_mock_collector() {
        let enabled: HashSet<String> =
            ["config-resolution", "alias-resolution", "in-source-testing"]
                .iter()
                .map(|s| s.to_string())
                .collect();

        // VitestConfigCollector + VitestInSourceCollector = 2
        assert_eq!(VitestPlugin.fact_collectors(&enabled).len(), 2);
    }

    #[test]
    fn disabling_config_resolution_excludes_config_collector_and_reducer() {
        let enabled: HashSet<String> = ["mock-detection", "alias-resolution", "in-source-testing"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        // VitestMockCollector + VitestInSourceCollector = 2
        assert_eq!(VitestPlugin.fact_collectors(&enabled).len(), 2);
        let reducers = VitestPlugin.graph_reducers(&enabled);
        let names: Vec<&str> = reducers.iter().map(|reducer| reducer.name()).collect();
        assert_eq!(names, ["VitestFactoryMock"]);
    }

    #[test]
    fn disabling_alias_resolution_excludes_alias_reducer() {
        let enabled: HashSet<String> = ["mock-detection", "config-resolution", "in-source-testing"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        assert_eq!(VitestPlugin.specifier_reducers(&enabled).len(), 0);
    }
}
