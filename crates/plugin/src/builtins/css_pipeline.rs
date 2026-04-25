//! Built-in CSS pipeline plugin.
//!
//! Wraps `CssPipelineCollector` behind the [`Plugin`] trait so it can be
//! registered, configured, and feature-toggled through the plugin system.
//!
//! The plugin exposes a single `"config-tracking"` feature (enabled by
//! default). When enabled, [`CssPipelineCollector`] is registered to mark
//! `postcss.config.*` and `tailwind.config.*` files with a
//! `'css_pipeline_config'` annotation.

use std::collections::HashSet;

use soll_facts::custom::css_pipeline::CssPipelineCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// CSS pipeline plugin.
///
/// Contributes config-tracking — marks `postcss.config.*` and
/// `tailwind.config.*` files with a `'css_pipeline_config'` annotation so
/// that a downstream reducer can wire them into the import graph.
///
/// The `"config-tracking"` feature is enabled by default. Disabling it
/// removes `CssPipelineCollector` from the pipeline.
#[derive(Debug)]
pub struct CssPipelinePlugin;

impl Plugin for CssPipelinePlugin {
    fn name(&self) -> &str {
        "css-pipeline"
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![PluginFeature {
            name: "config-tracking".to_string(),
            description: "Mark postcss.config.* and tailwind.config.* files with a css_pipeline_config annotation".to_string(),
            default_enabled: true,
        }]
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        if enabled.contains("config-tracking") {
            vec![Box::new(CssPipelineCollector::new())]
        } else {
            vec![]
        }
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![]
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_returns_css_pipeline() {
        assert_eq!(CssPipelinePlugin.name(), "css-pipeline");
    }

    #[test]
    fn features_returns_single_config_tracking_feature_enabled_by_default() {
        let features = CssPipelinePlugin.features();
        assert_eq!(features.len(), 1);
        let feature = &features[0];
        assert_eq!(feature.name, "config-tracking");
        assert!(feature.default_enabled);
    }

    #[test]
    fn config_tracking_enabled_returns_one_collector() {
        let enabled: HashSet<String> = ["config-tracking"].iter().map(|s| s.to_string()).collect();
        assert_eq!(CssPipelinePlugin.fact_collectors(&enabled).len(), 1);
        assert_eq!(CssPipelinePlugin.specifier_reducers(&enabled).len(), 0);
        assert_eq!(CssPipelinePlugin.graph_reducers(&enabled).len(), 0);
        assert_eq!(CssPipelinePlugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn config_tracking_disabled_returns_no_collectors() {
        let enabled: HashSet<String> = HashSet::new();
        assert_eq!(CssPipelinePlugin.fact_collectors(&enabled).len(), 0);
        assert_eq!(CssPipelinePlugin.graph_reducers(&enabled).len(), 0);
    }
}
