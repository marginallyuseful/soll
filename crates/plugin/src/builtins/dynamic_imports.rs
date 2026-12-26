//! Built-in dynamic-imports plugin.
//!
//! Wraps `DynamicRequireCollector` and `ReactLazyCollector` behind the
//! [`Plugin`] trait so they can be registered, configured, and
//! feature-toggled through the plugin system.

use std::collections::HashSet;

use soll_facts::custom::dynamic_require::DynamicRequireCollector;
use soll_facts::custom::react_lazy::ReactLazyCollector;
use soll_facts::custom::read_inputs::ReadInputsCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::import_patterns::ImportPatternsReducer;
use soll_graph::reducer::builtins::read_inputs::ReadInputsReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// Dynamic-imports plugin.
///
/// Contributes two fact collectors for patterns that introduce runtime-only
/// dependencies invisible to static `import`/`require` analysis:
///
/// - **require-detection**: `DynamicRequireCollector` finds `require()` calls
///   with non-literal arguments.
/// - **lazy-detection**: `ReactLazyCollector` finds each `import(...)` expression
///   in every syntactic position.
///
/// Both features are enabled by default. This plugin contributes no reducers
/// or projections.
#[derive(Debug)]
pub struct DynamicImportsPlugin;

impl Plugin for DynamicImportsPlugin {
    fn name(&self) -> &str {
        "dynamic-imports"
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "require-detection".to_string(),
                description: "Detect dynamic require() calls".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "lazy-detection".to_string(),
                description: "Detect React.lazy and similar lazy-loading patterns".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "read-inputs".to_string(),
                description:
                    "Detect the files that a test or a source module reads without an import"
                        .to_string(),
                default_enabled: true,
            },
        ]
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("require-detection") {
            collectors.push(Box::new(DynamicRequireCollector::new()));
        }
        if enabled.contains("lazy-detection") {
            collectors.push(Box::new(ReactLazyCollector::new()));
        }
        if enabled.contains("read-inputs") {
            collectors.push(Box::new(ReadInputsCollector::new()));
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
        if enabled.contains("lazy-detection") {
            reducers.push(Box::new(ImportPatternsReducer::new()));
        }
        if enabled.contains("read-inputs") {
            reducers.push(Box::new(ReadInputsReducer::new()));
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
    fn name_returns_dynamic_imports() {
        assert_eq!(DynamicImportsPlugin.name(), "dynamic-imports");
    }

    #[test]
    fn features_returns_expected_defaults() {
        let features = DynamicImportsPlugin.features();
        assert_eq!(features.len(), 3);

        let require = features
            .iter()
            .find(|f| f.name == "require-detection")
            .unwrap();
        assert!(require.default_enabled);

        let lazy = features
            .iter()
            .find(|f| f.name == "lazy-detection")
            .unwrap();
        assert!(lazy.default_enabled);
    }

    #[test]
    fn all_features_enabled_returns_expected_counts() {
        let enabled: HashSet<String> = ["require-detection", "lazy-detection", "read-inputs"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        assert_eq!(DynamicImportsPlugin.fact_collectors(&enabled).len(), 3);
        assert_eq!(DynamicImportsPlugin.specifier_reducers(&enabled).len(), 0);
        assert_eq!(DynamicImportsPlugin.graph_reducers(&enabled).len(), 2);
        assert_eq!(DynamicImportsPlugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn disabling_require_detection_excludes_require_collector() {
        let enabled: HashSet<String> = ["lazy-detection"].iter().map(|s| s.to_string()).collect();

        // Only ReactLazyCollector remains.
        assert_eq!(DynamicImportsPlugin.fact_collectors(&enabled).len(), 1);
    }

    #[test]
    fn disabling_lazy_detection_excludes_lazy_collector() {
        let enabled: HashSet<String> = ["require-detection"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        // Only DynamicRequireCollector remains.
        assert_eq!(DynamicImportsPlugin.fact_collectors(&enabled).len(), 1);
    }
}
