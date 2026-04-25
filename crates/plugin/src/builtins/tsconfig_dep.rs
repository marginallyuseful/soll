//! Built-in tsconfig dependency-tracking plugin.
//!
//! Wraps `TsconfigDepCollector` behind the [`Plugin`] trait so it can be
//! registered, configured, and feature-toggled through the plugin system.
//!
//! The plugin exposes a single `"dependency-tracking"` feature (enabled by
//! default). When enabled, [`TsconfigDepCollector`] is registered to mark
//! `tsconfig.json` / `tsconfig.*.json` data files with a `'tsconfig_dep'`
//! annotation and record their `extends` target.
//!
//! Note: `TsconfigDepReducer` (OOB-004) is provision-gated directly in
//! `compose_pipeline`, not returned here, matching the same pattern used by
//! `ViteConfigPlugin`.

use std::collections::HashSet;

use soll_facts::custom::traits::FactCollector;
use soll_facts::custom::tsconfig_dep::TsconfigDepCollector;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// Tsconfig dependency-tracking plugin.
///
/// Contributes config dependency tracking — marks `tsconfig.json` and
/// `tsconfig.*.json` files with a `'tsconfig_dep'` annotation and records
/// their `extends` path so that `TsconfigDepReducer` can wire them into the
/// import graph.
///
/// The `"dependency-tracking"` feature is enabled by default. Disabling it
/// removes `TsconfigDepCollector` from the pipeline.
#[derive(Debug)]
pub struct TsconfigDepPlugin;

impl Plugin for TsconfigDepPlugin {
    fn name(&self) -> &str {
        "tsconfig-dep"
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![PluginFeature {
            name: "dependency-tracking".to_string(),
            description:
                "Mark tsconfig*.json files and record extends path for dependency tracking"
                    .to_string(),
            default_enabled: true,
        }]
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        if enabled.contains("dependency-tracking") {
            vec![Box::new(TsconfigDepCollector::new())]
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
    /// `TsconfigDepReducer` is provision-gated directly in `compose_pipeline`
    /// (same pattern as `ViteConfigPlugin`) and is not returned here.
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
    fn name_returns_tsconfig_dep() {
        assert_eq!(TsconfigDepPlugin.name(), "tsconfig-dep");
    }

    #[test]
    fn features_returns_single_dependency_tracking_feature_enabled_by_default() {
        let features = TsconfigDepPlugin.features();
        assert_eq!(features.len(), 1);
        let feature = &features[0];
        assert_eq!(feature.name, "dependency-tracking");
        assert!(feature.default_enabled);
    }

    #[test]
    fn dependency_tracking_enabled_returns_one_collector() {
        let enabled: HashSet<String> = ["dependency-tracking"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(TsconfigDepPlugin.fact_collectors(&enabled).len(), 1);
        assert_eq!(TsconfigDepPlugin.specifier_reducers(&enabled).len(), 0);
        assert_eq!(TsconfigDepPlugin.graph_reducers(&enabled).len(), 0);
        assert_eq!(TsconfigDepPlugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn dependency_tracking_disabled_returns_no_collectors() {
        let enabled: HashSet<String> = HashSet::new();
        assert_eq!(TsconfigDepPlugin.fact_collectors(&enabled).len(), 0);
        assert_eq!(TsconfigDepPlugin.graph_reducers(&enabled).len(), 0);
    }
}
