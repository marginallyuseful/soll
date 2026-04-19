//! Built-in plugin for PHP projects.
//!
//! Registers a PHP export collector and the PHP specifier reducer.
//! No configurable features — all components are always active when the
//! plugin is enabled.

use std::collections::HashSet;

use soll_facts::custom::php_exports::PhpExportCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::php::PhpReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, ReducerPhase};

/// Built-in plugin for PHP projects.
///
/// Provides namespace-based export collection and specifier resolution for
/// PHP `use` statements. The specifier reducer runs at `ReducerPhase::Early`
/// so it executes before `ExactMatchReducer`.
#[derive(Debug)]
pub struct PhpPlugin;

impl Plugin for PhpPlugin {
    fn name(&self) -> &str {
        "php"
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![Box::new(PhpExportCollector::new())]
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![(ReducerPhase::Early, Box::new(PhpReducer::new()))]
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
    fn name_returns_php() {
        let plugin = PhpPlugin;
        assert_eq!(plugin.name(), "php");
    }

    #[test]
    fn no_features() {
        let plugin = PhpPlugin;
        assert!(plugin.features().is_empty());
    }

    #[test]
    fn correct_component_counts() {
        let plugin = PhpPlugin;
        let enabled = HashSet::new();

        assert_eq!(plugin.fact_collectors(&enabled).len(), 1);
        assert_eq!(plugin.specifier_reducers(&enabled).len(), 1);
        assert_eq!(plugin.graph_reducers(&enabled).len(), 0);
        assert_eq!(plugin.enrichment_reducers(&enabled).len(), 0);
    }
}
