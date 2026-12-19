//! Built-in plugin for Python projects.
//!
//! Registers the Python graph reducer, which adds the file-level edges of Python files.
//! The reducer gets the `sys.path` directories of pytest as import roots.

use std::collections::HashSet;

use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::python::PythonReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, ReducerPhase};

/// Built-in plugin for Python projects.
///
/// Its reducer is a graph reducer, because one Python import can give several edges.
#[derive(Debug)]
pub struct PythonPlugin;

impl Plugin for PythonPlugin {
    fn name(&self) -> &str {
        "python"
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![]
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![Box::new(PythonReducer::with_sys_path(
            super::pytest::sys_path_lookup,
        ))]
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::PluginRegistry;

    #[test]
    fn name_returns_python() {
        assert_eq!(PythonPlugin.name(), "python");
    }

    #[test]
    fn no_features() {
        assert!(PythonPlugin.features().is_empty());
    }

    #[test]
    fn python_plugin_gives_one_graph_reducer_named_python() {
        let enabled = HashSet::new();

        let reducers = PythonPlugin.graph_reducers(&enabled);

        assert_eq!(reducers.len(), 1);
        assert_eq!(reducers[0].name(), "Python");
        assert!(PythonPlugin.fact_collectors(&enabled).is_empty());
        assert!(PythonPlugin.specifier_reducers(&enabled).is_empty());
        assert!(PythonPlugin.enrichment_reducers(&enabled).is_empty());
    }

    #[test]
    fn default_registry_runs_the_python_reducer() {
        let registry = PluginRegistry::new().with_defaults();

        assert!(registry.enabled_names().contains(&"python"));
        assert!(registry
            .graph_reducers()
            .iter()
            .any(|reducer| reducer.name() == "Python"));
    }
}
