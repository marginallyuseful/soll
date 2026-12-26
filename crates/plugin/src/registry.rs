//! Registry that owns and composes [`Plugin`] instances.
//!
//! The registry is the single composition point for the plugin pipeline.
//! It collects fact collectors and reducers from all enabled plugins and
//! builds the fact collector registry and reducer pipeline.

use std::collections::{BTreeMap, HashMap, HashSet};

use soll_core::plugin_config::PluginConfig;
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_graph::compose::PluginReducers;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::builtins::generated_sources::config::GeneratedSourcesConfig;
use crate::builtins::generated_sources::GeneratedSourcesPlugin;
use crate::builtins::ts_cycles::TsCyclesPlugin;
use crate::traits::Plugin;

/// Owns all registered plugins and assembles pipelines from them.
///
/// Build with [`PluginRegistry::new`], chain [`.add()`](Self::add) calls, then
/// apply config via [`.with_config()`](Self::with_config). Use
/// [`build_fact_registry()`](Self::build_fact_registry) and the reducer methods
/// to extract components for the pipeline.
///
/// The registry replaces direct use of `FactCollectorRegistry::with_defaults()`
/// and parts of `compose_pipeline()`, centralising plugin composition in one
/// place so that config-driven enable/disable and feature toggles are handled
/// uniformly.
pub struct PluginRegistry {
    /// All registered plugins in insertion order.
    plugins: Vec<Box<dyn Plugin>>,
    /// Per-plugin feature overrides from config.
    overrides: HashMap<String, BTreeMap<String, bool>>,
    /// Plugins explicitly disabled by config.
    disabled: HashSet<String>,
}

impl PluginRegistry {
    /// Creates an empty registry with no plugins registered.
    ///
    /// Chain [`.add()`](Self::add) calls to register plugins, then optionally
    /// call [`.with_config()`](Self::with_config) to apply user configuration.
    pub fn new() -> Self {
        Self {
            plugins: Vec::new(),
            overrides: HashMap::new(),
            disabled: HashSet::new(),
        }
    }

    /// Registers all built-in plugins and returns `self` for chaining.
    pub fn with_defaults(mut self) -> Self {
        for plugin in crate::builtins::default_plugins() {
            self.plugins.push(plugin);
        }
        self
    }

    /// Registers a plugin and returns `self` for chaining.
    ///
    /// Plugins are stored in insertion order. The `Plugin + 'static` bound is
    /// required so the plugin can be stored as a trait object without borrowing
    /// from the caller's stack.
    ///
    /// The name `add` is intentional — it mirrors the builder idiom used
    /// throughout the pipeline (e.g. `FactCollectorRegistry::add`).
    /// The `should_implement_trait` lint is suppressed because implementing
    /// `std::ops::Add` here would be semantically misleading.
    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, plugin: impl Plugin + 'static) -> Self {
        self.plugins.push(Box::new(plugin));
        self
    }

    /// Replaces an existing plugin by name with a new instance.
    ///
    /// If a plugin with the same [`name()`](Plugin::name) exists, it is replaced
    /// in-place, preserving insertion order. If no matching plugin is found, the
    /// new plugin is appended at the end. Returns `self` for chaining.
    ///
    /// This is the mechanism for providing runtime config to plugins that need
    /// it (e.g. replacing the default no-op `GeneratedPlugin` with one that
    /// holds a `GeneratedConfig`).
    pub fn replace(mut self, plugin: impl Plugin + 'static) -> Self {
        let new_name = plugin.name().to_string();
        let boxed: Box<dyn Plugin> = Box::new(plugin);
        if let Some(pos) = self.plugins.iter().position(|p| p.name() == new_name) {
            self.plugins[pos] = boxed;
        } else {
            self.plugins.push(boxed);
        }
        self
    }

    /// Applies user configuration from `soll.toml` to the registry.
    ///
    /// Walks the [`PluginConfig`] entries and records which plugins are disabled
    /// and which features have been overridden. This does not remove plugins from
    /// the internal list — disabled plugins are simply skipped during pipeline
    /// assembly.
    ///
    /// Returns `Err` with a message for the user when the configuration of a
    /// plugin is not valid.
    pub fn with_config(mut self, config: &PluginConfig) -> Result<Self, String> {
        for (name, entry) in &config.plugins {
            if !entry.is_enabled() {
                self.disabled.insert(name.clone());
                continue;
            }
            if let Some(overrides) = entry.feature_overrides() {
                self.overrides.insert(name.clone(), overrides.clone());
            }
        }
        let generated_sources =
            GeneratedSourcesConfig::from_plugin_config(config).map_err(|error| {
                format!("invalid [plugins.generated-sources] in soll.toml: {error}")
            })?;
        let ts_cycles = TsCyclesPlugin::from_plugin_config(config)
            .map_err(|error| format!("invalid [plugins.ts-cycles] in soll.toml: {error}"))?;
        let registry = match generated_sources {
            Some(rules) => self.replace(GeneratedSourcesPlugin::new().with_config(rules)),
            None => self,
        };
        Ok(match ts_cycles {
            Some(plugin) => registry.replace(plugin),
            None => registry,
        })
    }

    /// Returns the names of all registered plugins in insertion order.
    ///
    /// Includes disabled plugins. Use [`enabled_names`](Self::enabled_names)
    /// to get only the active ones.
    pub fn names(&self) -> Vec<&str> {
        self.plugins.iter().map(|p| p.name()).collect()
    }

    /// Returns the names of plugins that are not disabled by config.
    ///
    /// Preserves insertion order. A plugin is "enabled" unless its config entry
    /// is `PluginEntry::Enabled(false)`.
    pub fn enabled_names(&self) -> Vec<&str> {
        self.plugins
            .iter()
            .filter(|p| !self.disabled.contains(p.name()))
            .map(|p| p.name())
            .collect()
    }

    /// Looks up a plugin by name, returning a reference to the trait object.
    ///
    /// Returns `None` if no plugin with that name has been registered.
    /// Does not check whether the plugin is enabled.
    pub fn get(&self, name: &str) -> Option<&dyn Plugin> {
        self.plugins
            .iter()
            .find(|p| p.name() == name)
            .map(|p| p.as_ref())
    }

    /// Computes the set of enabled feature names for a given plugin.
    ///
    /// For each feature declared by the plugin, the override from config takes
    /// precedence; otherwise `default_enabled` applies. Returns an empty set
    /// when the plugin is not found.
    pub fn enabled_features(&self, plugin_name: &str) -> HashSet<String> {
        let plugin = match self.get(plugin_name) {
            Some(p) => p,
            None => return HashSet::new(),
        };
        let mut features = HashSet::new();
        for feat in plugin.features() {
            let enabled = self
                .overrides
                .get(plugin_name)
                .and_then(|o| o.get(&feat.name))
                .copied()
                .unwrap_or(feat.default_enabled);
            if enabled {
                features.insert(feat.name);
            }
        }
        features
    }

    /// Assembles a [`FactCollectorRegistry`] from all enabled plugins.
    ///
    /// Iterates enabled plugins in insertion order, calls each plugin's
    /// [`fact_collectors`](Plugin::fact_collectors) with its resolved features,
    /// and adds the resulting collectors to the registry via
    /// [`add_boxed`](FactCollectorRegistry::add_boxed).
    pub fn build_fact_registry(&self) -> FactCollectorRegistry {
        let mut registry = FactCollectorRegistry::new();
        for plugin in &self.plugins {
            if self.disabled.contains(plugin.name()) {
                continue;
            }
            let features = self.enabled_features(plugin.name());
            for collector in plugin.fact_collectors(&features) {
                registry = registry.add_boxed(collector);
            }
        }
        registry
    }

    /// Returns specifier reducers from enabled plugins that run before core reducers.
    ///
    /// These handle language-specific resolution (Kotlin, PHP, Rust, GHA) and
    /// must run before `ExactMatchReducer`.
    pub fn early_specifier_reducers(&self) -> Vec<Box<dyn SpecifierReducer>> {
        self.collect_specifier_reducers(crate::traits::ReducerPhase::Early)
    }

    /// Returns specifier reducers from enabled plugins that run after core reducers.
    ///
    /// These handle framework aliases (e.g. VitestAlias) and run after
    /// `ExactMatch` but before `Workspace`/`TsconfigPaths`.
    pub fn late_specifier_reducers(&self) -> Vec<Box<dyn SpecifierReducer>> {
        self.collect_specifier_reducers(crate::traits::ReducerPhase::Late)
    }

    /// Collects specifier reducers for a given phase from all enabled plugins.
    fn collect_specifier_reducers(
        &self,
        phase: crate::traits::ReducerPhase,
    ) -> Vec<Box<dyn SpecifierReducer>> {
        let mut reducers = Vec::new();
        for plugin in &self.plugins {
            if self.disabled.contains(plugin.name()) {
                continue;
            }
            let features = self.enabled_features(plugin.name());
            for (p, reducer) in plugin.specifier_reducers(&features) {
                if p == phase {
                    reducers.push(reducer);
                }
            }
        }
        reducers
    }

    /// Returns graph reducers from all enabled plugins.
    ///
    /// Graph reducers operate on the fully-built graph and can add/remove edges
    /// (e.g. Jest mock rewiring, React.lazy dynamic edges).
    pub fn graph_reducers(&self) -> Vec<Box<dyn GraphReducer>> {
        let mut reducers = Vec::new();
        for plugin in &self.plugins {
            if self.disabled.contains(plugin.name()) {
                continue;
            }
            let features = self.enabled_features(plugin.name());
            reducers.extend(plugin.graph_reducers(&features));
        }
        reducers
    }

    /// Returns enrichment reducers from all enabled plugins.
    ///
    /// Enrichment reducers attach metadata to graph nodes (e.g. test markers,
    /// mock annotations) after the graph structure is finalised.
    pub fn enrichment_reducers(&self) -> Vec<Box<dyn EnrichmentReducer>> {
        let mut reducers = Vec::new();
        for plugin in &self.plugins {
            if self.disabled.contains(plugin.name()) {
                continue;
            }
            let features = self.enabled_features(plugin.name());
            reducers.extend(plugin.enrichment_reducers(&features));
        }
        reducers
    }

    /// Returns `true` when an enabled plugin reads files other than the file
    /// that an edit changes.
    ///
    /// A caller that reuses the cached graph of HEAD for an uncommitted edit
    /// must keep the full rebuild when this returns `true`. A disabled plugin
    /// does not count.
    pub fn reads_other_files(&self) -> bool {
        self.plugins
            .iter()
            .filter(|plugin| !self.disabled.contains(plugin.name()))
            .any(|plugin| plugin.reads_other_files())
    }

    /// Assembles a [`PluginReducers`] from all enabled plugins.
    ///
    /// Collects early/late specifier reducers, graph reducers, and enrichment
    /// reducers into a single struct that can be passed to
    /// [`compose_pipeline`](soll_graph::compose::compose_pipeline).
    pub fn build_reducers(&self) -> PluginReducers {
        PluginReducers {
            early_specifier_reducers: self.early_specifier_reducers(),
            late_specifier_reducers: self.late_specifier_reducers(),
            graph_reducers: self.graph_reducers(),
            enrichment_reducers: self.enrichment_reducers(),
        }
    }
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::{Plugin, PluginFeature, ReducerPhase};
    use soll_core::plugin_config::{PluginConfig, PluginEntry};
    use soll_facts::custom::traits::FactCollector;
    use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
    use std::collections::HashSet;

    #[derive(Debug)]
    struct TestPlugin {
        name: &'static str,
    }

    impl Plugin for TestPlugin {
        fn name(&self) -> &str {
            self.name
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
            vec![]
        }
        fn enrichment_reducers(
            &self,
            _enabled: &HashSet<String>,
        ) -> Vec<Box<dyn EnrichmentReducer>> {
            vec![]
        }
        fn features(&self) -> Vec<PluginFeature> {
            vec![
                PluginFeature {
                    name: "feat-a".to_string(),
                    description: "Feature A".to_string(),
                    default_enabled: true,
                },
                PluginFeature {
                    name: "feat-b".to_string(),
                    description: "Feature B".to_string(),
                    default_enabled: false,
                },
            ]
        }
    }

    #[test]
    fn registry_names_lists_all_plugins() {
        let reg = PluginRegistry::new()
            .add(TestPlugin { name: "alpha" })
            .add(TestPlugin { name: "beta" });
        let names = reg.names();
        assert_eq!(names, vec!["alpha", "beta"]);
    }

    #[test]
    fn registry_get_finds_plugin_by_name() {
        let reg = PluginRegistry::new().add(TestPlugin { name: "alpha" });
        assert!(reg.get("alpha").is_some());
        assert!(reg.get("nonexistent").is_none());
    }

    #[test]
    fn enabled_features_uses_defaults_when_no_config() {
        let reg = PluginRegistry::new().add(TestPlugin { name: "alpha" });
        let features = reg.enabled_features("alpha");
        assert!(features.contains("feat-a"));
        assert!(!features.contains("feat-b"));
    }

    #[test]
    fn enabled_features_applies_overrides() {
        let mut overrides = std::collections::BTreeMap::new();
        overrides.insert("feat-a".to_string(), false);
        overrides.insert("feat-b".to_string(), true);
        let mut plugin_map = std::collections::BTreeMap::new();
        plugin_map.insert("alpha".to_string(), PluginEntry::Features(overrides));
        let config = PluginConfig {
            plugins: plugin_map,
        };

        let reg = PluginRegistry::new()
            .add(TestPlugin { name: "alpha" })
            .with_config(&config)
            .expect("a valid config");
        let features = reg.enabled_features("alpha");
        assert!(!features.contains("feat-a"));
        assert!(features.contains("feat-b"));
    }

    #[test]
    fn disabled_plugin_excluded_from_names() {
        let mut plugin_map = std::collections::BTreeMap::new();
        plugin_map.insert("alpha".to_string(), PluginEntry::Enabled(false));
        let config = PluginConfig {
            plugins: plugin_map,
        };

        let reg = PluginRegistry::new()
            .add(TestPlugin { name: "alpha" })
            .add(TestPlugin { name: "beta" })
            .with_config(&config)
            .expect("a valid config");
        let names = reg.enabled_names();
        assert_eq!(names, vec!["beta"]);
    }

    fn generated_sources_plugins(rule: &str) -> PluginConfig {
        toml::from_str(&format!("[generated-sources]\nrules = [{rule}]")).expect("a plugins table")
    }

    #[test]
    fn generated_sources_registry_has_the_same_reducers_with_and_without_a_configured_rule() {
        let config = generated_sources_plugins(
            r#"{ output = "generated/{path}_pb.ts", sources = ["proto/{path}.proto"] }"#,
        );

        let configured = PluginRegistry::new()
            .with_defaults()
            .with_config(&config)
            .expect("a valid config");
        let plain = PluginRegistry::new()
            .with_defaults()
            .with_config(&PluginConfig::default())
            .expect("a valid config");

        assert_eq!(
            configured.early_specifier_reducers().len(),
            plain.early_specifier_reducers().len()
        );
        assert_eq!(
            configured.graph_reducers().len(),
            plain.graph_reducers().len()
        );
    }

    #[test]
    fn generated_sources_registry_returns_an_error_for_an_invalid_rule() {
        let config = generated_sources_plugins(
            r#"{ output = "generated/{path}_pb.ts", sources = ["proto/{name}.proto"] }"#,
        );

        let error = PluginRegistry::new()
            .with_defaults()
            .with_config(&config)
            .err();

        assert_eq!(
            error.as_deref(),
            Some(
                "invalid [plugins.generated-sources] in soll.toml: source 'proto/{name}.proto': \
                 placeholder '{name}' is not in output 'generated/{path}_pb.ts'"
            )
        );
    }
}
