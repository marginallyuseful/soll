//! Built-in Vite config plugin.
//!
//! Wraps `ViteConfigCollector` behind the [`Plugin`] trait so it can be
//! registered, configured, and feature-toggled through the plugin system.
//!
//! The plugin exposes a single `"config-tracking"` feature (enabled by
//! default). When enabled, [`ViteConfigCollector`] is registered to mark
//! `vite.config.*` files with a `'vite_config'` annotation.
//!
//! Note: `ViteConfigReducer` (OOB-002) is provision-gated directly in
//! `compose_pipeline`, not returned here, matching the same pattern used
//! by `BundlerReducer`.

use std::collections::HashSet;

use soll_facts::custom::traits::FactCollector;
use soll_facts::custom::vite_config::ViteConfigCollector;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// Vite framework plugin.
///
/// Contributes config-tracking — marks `vite.config.*` files with a
/// `'vite_config'` annotation so that `ViteConfigReducer` can wire them
/// into the import graph.
///
/// The `"config-tracking"` feature is enabled by default. Disabling it
/// removes `ViteConfigCollector` from the pipeline.
#[derive(Debug)]
pub struct ViteConfigPlugin;

impl Plugin for ViteConfigPlugin {
    fn name(&self) -> &str {
        "vite-config"
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![PluginFeature {
            name: "config-tracking".to_string(),
            description: "Mark vite.config.* files with a vite_config annotation".to_string(),
            default_enabled: true,
        }]
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        if enabled.contains("config-tracking") {
            vec![Box::new(ViteConfigCollector::new())]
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

    /// Returns no graph reducers.
    ///
    /// `ViteConfigReducer` is provision-gated directly in `compose_pipeline`
    /// (same pattern as `BundlerReducer`) and is not returned here.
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
    fn name_returns_vite_config() {
        assert_eq!(ViteConfigPlugin.name(), "vite-config");
    }

    #[test]
    fn features_returns_single_config_tracking_feature_enabled_by_default() {
        let features = ViteConfigPlugin.features();
        assert_eq!(features.len(), 1);
        let feature = &features[0];
        assert_eq!(feature.name, "config-tracking");
        assert!(feature.default_enabled);
    }

    #[test]
    fn config_tracking_enabled_returns_one_collector() {
        let enabled: HashSet<String> = ["config-tracking"].iter().map(|s| s.to_string()).collect();
        assert_eq!(ViteConfigPlugin.fact_collectors(&enabled).len(), 1);
        assert_eq!(ViteConfigPlugin.specifier_reducers(&enabled).len(), 0);
        assert_eq!(ViteConfigPlugin.graph_reducers(&enabled).len(), 0);
        assert_eq!(ViteConfigPlugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn config_tracking_disabled_returns_no_collectors() {
        let enabled: HashSet<String> = HashSet::new();
        assert_eq!(ViteConfigPlugin.fact_collectors(&enabled).len(), 0);
        assert_eq!(ViteConfigPlugin.graph_reducers(&enabled).len(), 0);
    }
}
