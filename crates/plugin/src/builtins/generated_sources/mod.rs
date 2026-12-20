pub mod config;
pub mod pattern;
pub mod reducer;
pub mod suggest;

use std::collections::HashSet;
use std::sync::Arc;

use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, ReducerPhase};

use self::config::{GeneratedSourcesConfig, PLUGIN_NAME};
use self::reducer::{GeneratedSourcesGraphReducer, GeneratedSourcesSpecifierReducer};

#[derive(Debug, Default)]
pub struct GeneratedSourcesPlugin {
    config: Option<Arc<GeneratedSourcesConfig>>,
}

impl GeneratedSourcesPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_config(mut self, config: GeneratedSourcesConfig) -> Self {
        self.config = (!config.is_empty()).then(|| Arc::new(config));
        self
    }
}

impl Plugin for GeneratedSourcesPlugin {
    fn name(&self) -> &str {
        PLUGIN_NAME
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![]
    }

    fn reads_other_files(&self) -> bool {
        self.config.is_some()
    }

    fn specifier_reducers(
        &self,
        _enabled: &HashSet<String>,
    ) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        match &self.config {
            Some(config) => vec![(
                ReducerPhase::Early,
                Box::new(GeneratedSourcesSpecifierReducer::new(Arc::clone(config))),
            )],
            None => vec![],
        }
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        match &self.config {
            Some(config) => vec![Box::new(GeneratedSourcesGraphReducer::new(Arc::clone(
                config,
            )))],
            None => vec![],
        }
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtins::generated_sources::config::GeneratedSourceRule;

    #[test]
    fn generated_sources_plugin_without_rules_adds_no_reducers() {
        let plugin = GeneratedSourcesPlugin::new().with_config(GeneratedSourcesConfig::default());
        let enabled = HashSet::new();

        assert_eq!(plugin.name(), "generated-sources");
        assert_eq!(plugin.specifier_reducers(&enabled).len(), 0);
        assert_eq!(plugin.graph_reducers(&enabled).len(), 0);
    }

    #[test]
    fn generated_sources_plugin_with_rules_adds_an_early_reducer_and_a_graph_reducer() {
        let rule = GeneratedSourceRule::new("generated/{path}_pb.ts", &["proto/{path}.proto"])
            .expect("a valid rule");
        let plugin =
            GeneratedSourcesPlugin::new().with_config(GeneratedSourcesConfig::new(vec![rule]));
        let enabled = HashSet::new();

        let specifier_reducers = plugin.specifier_reducers(&enabled);
        assert_eq!(specifier_reducers.len(), 1);
        assert_eq!(specifier_reducers[0].0, ReducerPhase::Early);
        assert_eq!(plugin.graph_reducers(&enabled).len(), 1);
    }
}
