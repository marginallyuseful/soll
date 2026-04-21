//! Built-in Cloudflare Workers plugin.
//!
//! Wraps `WranglerConfigCollector`, `MiniflareWorkerRefCollector`,
//! `WranglerConfigReducer`, and `MiniflareWorkerRefReducer` behind the
//! [`Plugin`] trait so they can be registered, configured, and
//! feature-toggled through the plugin system.

use std::collections::HashSet;

use soll_facts::custom::miniflare_worker_ref::MiniflareWorkerRefCollector;
use soll_facts::custom::traits::FactCollector;
use soll_facts::custom::wrangler_config::WranglerConfigCollector;
use soll_graph::reducer::builtins::miniflare_worker_ref::MiniflareWorkerRefReducer;
use soll_graph::reducer::builtins::wrangler_config::WranglerConfigReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature, ReducerPhase};

/// Cloudflare Workers framework plugin.
///
/// Contributes wrangler config parsing, Miniflare test-to-worker binding,
/// cloudflare:* specifier resolution, and service binding traversal.
///
/// Auto-detected when package.json devDependencies contain
/// `miniflare`, `@cloudflare/vitest-pool-workers`, or `wrangler`.
///
/// Features:
/// - **config-resolution**: `WranglerConfigCollector` parses `wrangler.toml`/
///   `wrangler.jsonc` and makes config facts available for graph construction.
/// - **miniflare-detection**: `MiniflareWorkerRefCollector` detects Miniflare
///   constructors in test files. `MiniflareWorkerRefReducer` links tests to
///   worker source via those references.
/// - **specifier-resolution**: `WranglerConfigReducer` resolves `cloudflare:*`
///   virtual module specifiers. Runs in [`ReducerPhase::Early`] so these
///   specifiers are handled before other reducers attempt them.
#[derive(Debug)]
pub struct CloudflarePlugin;

impl Plugin for CloudflarePlugin {
    /// Returns `"cloudflare"` as the unique plugin identifier.
    fn name(&self) -> &str {
        "cloudflare"
    }

    /// Declares three independently-toggleable features.
    ///
    /// All are enabled by default:
    /// - `config-resolution` — wrangler config parsing
    /// - `miniflare-detection` — Miniflare constructor detection + graph linking
    /// - `specifier-resolution` — `cloudflare:*` specifier resolution
    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "config-resolution".to_string(),
                description: "Parse wrangler.toml/jsonc and wire into import graph".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "miniflare-detection".to_string(),
                description: "Detect Miniflare constructors and link tests to worker source"
                    .to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "specifier-resolution".to_string(),
                description: "Resolve cloudflare:* virtual module specifiers".to_string(),
                default_enabled: true,
            },
        ]
    }

    /// Returns fact collectors gated by feature flags.
    ///
    /// - `"config-resolution"` enables `WranglerConfigCollector`
    /// - `"miniflare-detection"` enables `MiniflareWorkerRefCollector`
    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("config-resolution") {
            collectors.push(Box::new(WranglerConfigCollector::new()));
        }
        if enabled.contains("miniflare-detection") {
            collectors.push(Box::new(MiniflareWorkerRefCollector::new()));
        }
        collectors
    }

    /// Returns specifier reducers gated by feature flags.
    ///
    /// - `"specifier-resolution"` enables `WranglerConfigReducer` at
    ///   [`ReducerPhase::Early`] so `cloudflare:*` specifiers are resolved
    ///   before other reducers attempt them.
    fn specifier_reducers(
        &self,
        enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        let mut reducers = Vec::new();
        if enabled.contains("specifier-resolution") {
            reducers.push((
                ReducerPhase::Early,
                Box::new(WranglerConfigReducer) as Box<dyn SpecifierReducer>,
            ));
        }
        reducers
    }

    /// Returns graph reducers gated by feature flags.
    ///
    /// - `"miniflare-detection"` enables `MiniflareWorkerRefReducer`
    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        let mut reducers: Vec<Box<dyn GraphReducer>> = Vec::new();
        if enabled.contains("miniflare-detection") {
            reducers.push(Box::new(MiniflareWorkerRefReducer::new()));
        }
        reducers
    }

    /// Returns an empty vec — this plugin has no enrichment reducers.
    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_returns_cloudflare() {
        assert_eq!(CloudflarePlugin.name(), "cloudflare");
    }

    #[test]
    fn features_returns_expected_defaults() {
        let features = CloudflarePlugin.features();
        assert_eq!(features.len(), 3);

        for feat in &features {
            assert!(
                feat.default_enabled,
                "feature '{}' should be enabled by default",
                feat.name
            );
        }

        let names: Vec<&str> = features.iter().map(|f| f.name.as_str()).collect();
        assert!(names.contains(&"config-resolution"));
        assert!(names.contains(&"miniflare-detection"));
        assert!(names.contains(&"specifier-resolution"));
    }

    #[test]
    fn all_features_enabled_returns_expected_counts() {
        let enabled: HashSet<String> = [
            "config-resolution",
            "miniflare-detection",
            "specifier-resolution",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();

        assert_eq!(CloudflarePlugin.fact_collectors(&enabled).len(), 2);
        assert_eq!(CloudflarePlugin.specifier_reducers(&enabled).len(), 1);
        assert_eq!(CloudflarePlugin.graph_reducers(&enabled).len(), 1);
        assert_eq!(CloudflarePlugin.enrichment_reducers(&enabled).len(), 0);
    }

    #[test]
    fn specifier_reducer_uses_early_phase() {
        let enabled: HashSet<String> = ["specifier-resolution"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let reducers = CloudflarePlugin.specifier_reducers(&enabled);
        assert_eq!(reducers.len(), 1);
        assert_eq!(reducers[0].0, ReducerPhase::Early);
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
    fn disabling_miniflare_detection_excludes_collector_and_graph_reducer() {
        let enabled: HashSet<String> = ["config-resolution", "specifier-resolution"]
            .iter()
            .map(|s| s.to_string())
            .collect();

        // Only WranglerConfigCollector remains.
        assert_eq!(CloudflarePlugin.fact_collectors(&enabled).len(), 1);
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
}
