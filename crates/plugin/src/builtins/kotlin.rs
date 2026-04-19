//! Built-in plugin for Kotlin projects.
//!
//! Registers the Kotlin specifier reducer for resolving Kotlin import
//! statements. No configurable features and no fact collectors — the
//! reducer is always active when the plugin is enabled.

use std::collections::HashSet;

use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::kotlin::KotlinReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, ReducerPhase};

/// Built-in plugin for Kotlin/JVM projects.
///
/// Provides Kotlin import specifier resolution. The reducer runs at
/// `ReducerPhase::Early` so it executes before `ExactMatchReducer`.
#[derive(Debug)]
pub struct KotlinPlugin;

impl Plugin for KotlinPlugin {
    fn name(&self) -> &str {
        "kotlin"
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![]
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![(ReducerPhase::Early, Box::new(KotlinReducer::new()))]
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
    fn name_returns_kotlin() {
        let plugin = KotlinPlugin;
        assert_eq!(plugin.name(), "kotlin");
    }

    #[test]
    fn no_features() {
        let plugin = KotlinPlugin;
        assert!(plugin.features().is_empty());
    }

    #[test]
    fn correct_component_counts() {
        let plugin = KotlinPlugin;
        let enabled = HashSet::new();

        assert_eq!(plugin.fact_collectors(&enabled).len(), 0);
        assert_eq!(plugin.specifier_reducers(&enabled).len(), 1);
        assert_eq!(plugin.graph_reducers(&enabled).len(), 0);
        assert_eq!(plugin.enrichment_reducers(&enabled).len(), 0);
    }
}
