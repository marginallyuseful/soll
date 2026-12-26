//! Built-in plugin for Rust projects.
//!
//! Registers cfg-propagation, test-detection, macro-use tracking, visibility
//! analysis, and test-filter enrichment. All features are on by default;
//! individual features can be toggled via `soll.toml`.

use std::collections::HashSet;

use soll_facts::custom::rust_cfg::RustCfgCollector;
use soll_facts::custom::rust_includes::RustIncludeCollector;
use soll_facts::custom::rust_macro_use::RustMacroUseCollector;
use soll_facts::custom::rust_path_refs::RustPathRefCollector;
use soll_facts::custom::rust_test::RustTestDetector;
use soll_facts::custom::rust_visibility::RustVisibilityCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::rust::RustReducer;
use soll_graph::reducer::builtins::rust_include_edges::RustIncludeEdgeReducer;
use soll_graph::reducer::builtins::rust_path_edges::RustPathEdgeReducer;
use soll_graph::reducer::builtins::rust_test_filter::RustTestFilterEnricher;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// Built-in plugin for Rust workspaces.
///
/// Provides cfg-propagation, test-detection, macro-use tracking, visibility
/// analysis, and test-filter enrichment. The specifier reducer (`RustReducer`)
/// always runs at `ReducerPhase::Early` regardless of feature flags because
/// basic Rust module resolution is required whenever the plugin is enabled.
#[derive(Debug)]
pub struct RustPlugin;

impl Plugin for RustPlugin {
    fn name(&self) -> &str {
        "rust"
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "cfg-propagation".to_string(),
                description: "Propagate #[cfg(…)] attributes through the import graph".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "test-detection".to_string(),
                description: "Detect #[cfg(test)] and #[test] annotations".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "macro-use".to_string(),
                description: "Track #[macro_use] and macro_rules! re-exports".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "visibility".to_string(),
                description: "Collect pub/pub(crate)/pub(super) visibility modifiers".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "include-edges".to_string(),
                description: "Add import edges for the files that an include macro pulls in"
                    .to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "path-edges".to_string(),
                description: "Add import edges for Rust paths named without a top-level use"
                    .to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "test-filters".to_string(),
                description: "Enrich graph nodes with Rust test-filter metadata".to_string(),
                default_enabled: true,
            },
        ]
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("cfg-propagation") {
            collectors.push(Box::new(RustCfgCollector::new()));
        }
        if enabled.contains("test-detection") {
            collectors.push(Box::new(RustTestDetector::new()));
        }
        if enabled.contains("macro-use") {
            collectors.push(Box::new(RustMacroUseCollector::new()));
        }
        if enabled.contains("visibility") {
            collectors.push(Box::new(RustVisibilityCollector::new()));
        }
        if enabled.contains("include-edges") {
            collectors.push(Box::new(RustIncludeCollector::new()));
        }
        if enabled.contains("path-edges") {
            collectors.push(Box::new(RustPathRefCollector::new()));
        }
        collectors
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![(ReducerPhase::Early, Box::new(RustReducer::new()))]
    }

    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        let mut reducers: Vec<Box<dyn GraphReducer>> = Vec::new();
        if enabled.contains("include-edges") {
            reducers.push(Box::new(RustIncludeEdgeReducer::new()));
        }
        if enabled.contains("path-edges") {
            reducers.push(Box::new(RustPathEdgeReducer::new()));
        }
        reducers
    }

    fn enrichment_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        let mut reducers: Vec<Box<dyn EnrichmentReducer>> = Vec::new();
        if enabled.contains("test-filters") {
            reducers.push(Box::new(RustTestFilterEnricher::new()));
        }
        reducers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_returns_rust() {
        let plugin = RustPlugin;
        assert_eq!(plugin.name(), "rust");
    }

    #[test]
    fn features_returns_seven_with_correct_defaults() {
        let plugin = RustPlugin;
        let features = plugin.features();
        assert_eq!(features.len(), 7);

        let names: Vec<&str> = features.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"cfg-propagation"));
        assert!(names.contains(&"test-detection"));
        assert!(names.contains(&"macro-use"));
        assert!(names.contains(&"visibility"));
        assert!(names.contains(&"test-filters"));
        assert!(names.contains(&"include-edges"));
        assert!(names.contains(&"path-edges"));

        // All features are enabled by default.
        for feat in &features {
            assert!(
                feat.default_enabled,
                "{} should be on by default",
                feat.name
            );
        }
    }

    #[test]
    fn all_features_enabled_produces_correct_component_counts() {
        let plugin = RustPlugin;
        let all: HashSet<String> = plugin.features().into_iter().map(|f| f.name).collect();

        assert_eq!(plugin.fact_collectors(&all).len(), 6);
        assert_eq!(plugin.specifier_reducers(&all).len(), 1);
        assert_eq!(plugin.graph_reducers(&all).len(), 2);
        assert_eq!(plugin.enrichment_reducers(&all).len(), 1);
    }

    #[test]
    fn path_edges_disabled_drops_its_collector_and_its_graph_reducer() {
        let plugin = RustPlugin;
        let mut enabled: HashSet<String> = plugin.features().into_iter().map(|f| f.name).collect();
        enabled.remove("path-edges");

        assert_eq!(plugin.fact_collectors(&enabled).len(), 5);
        assert_eq!(plugin.graph_reducers(&enabled).len(), 1);
    }

    #[test]
    fn test_filters_disabled_produces_no_enrichment_reducers() {
        let plugin = RustPlugin;
        let mut enabled: HashSet<String> = plugin.features().into_iter().map(|f| f.name).collect();
        enabled.remove("test-filters");

        assert_eq!(plugin.enrichment_reducers(&enabled).len(), 0);
        // Specifier reducer is always present regardless of features.
        assert_eq!(plugin.specifier_reducers(&enabled).len(), 1);
    }
}
