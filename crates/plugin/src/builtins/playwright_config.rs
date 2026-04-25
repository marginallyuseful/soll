//! Built-in Playwright config plugin.
//!
//! Wraps `PlaywrightConfigCollector` behind the [`Plugin`] trait so it can be
//! registered, configured, and feature-toggled through the plugin system.
//!
//! The plugin exposes a single `"config-tracking"` feature (enabled by
//! default). When enabled, [`PlaywrightConfigCollector`] is registered to mark
//! `playwright.config.*` files with a `'playwright_config'` annotation and
//! `global-setup.*` / `global-teardown.*` / `playwright-global-setup.*` files
//! with a `'playwright_setup'` annotation.

use std::collections::HashSet;

use soll_facts::custom::playwright_config::PlaywrightConfigCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// Playwright framework plugin.
///
/// Contributes config-tracking — marks `playwright.config.*` files with a
/// `'playwright_config'` annotation and global setup/teardown files with a
/// `'playwright_setup'` annotation so that downstream reducers can wire
/// them into the import graph.
///
/// The `"config-tracking"` feature is enabled by default. Disabling it
/// removes `PlaywrightConfigCollector` from the pipeline.
#[derive(Debug)]
pub struct PlaywrightConfigPlugin;

impl Plugin for PlaywrightConfigPlugin {
    fn name(&self) -> &str {
        "playwright-config"
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![PluginFeature {
            name: "config-tracking".to_string(),
            description: "Mark playwright.config.* files with a playwright_config annotation and setup/teardown files with a playwright_setup annotation".to_string(),
            default_enabled: true,
        }]
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        if enabled.contains("config-tracking") {
            vec![Box::new(PlaywrightConfigCollector::new())]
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
    fn name_returns_playwright_config() {
        assert_eq!(PlaywrightConfigPlugin.name(), "playwright-config");
    }

    #[test]
    fn features_returns_single_config_tracking_feature_enabled_by_default() {
        let features = PlaywrightConfigPlugin.features();
        assert_eq!(features.len(), 1);
        let feature = &features[0];
        assert_eq!(feature.name, "config-tracking");
        assert!(feature.default_enabled);
    }

    #[test]
    fn config_tracking_enabled_returns_one_collector() {
        let enabled: HashSet<String> = ["config-tracking"].iter().map(|s| s.to_string()).collect();
        assert_eq!(PlaywrightConfigPlugin.fact_collectors(&enabled).len(), 1);
        assert_eq!(PlaywrightConfigPlugin.specifier_reducers(&enabled).len(), 0);
        assert_eq!(PlaywrightConfigPlugin.graph_reducers(&enabled).len(), 0);
        assert_eq!(
            PlaywrightConfigPlugin.enrichment_reducers(&enabled).len(),
            0
        );
    }

    #[test]
    fn config_tracking_disabled_returns_no_collectors() {
        let enabled: HashSet<String> = HashSet::new();
        assert_eq!(PlaywrightConfigPlugin.fact_collectors(&enabled).len(), 0);
        assert_eq!(PlaywrightConfigPlugin.graph_reducers(&enabled).len(), 0);
    }
}
