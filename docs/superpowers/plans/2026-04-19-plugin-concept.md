# Plugin Concept Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Introduce a `Plugin` trait that groups related fact collectors, reducers, and CLI projections into cohesive units, then migrate all existing built-in collectors/reducers into plugins.

**Architecture:** A new `crates/plugin` crate defines the `Plugin` trait, `PluginRegistry`, `PluginFeature`, `ProjectionContext`, and config types. Built-in plugins (jest, vitest, bun, rust, php, kotlin, gha, dynamic-imports) are implemented in `crates/plugin/src/builtins/`. The CLI and pipeline composition are refactored to use the registry instead of manual wiring. The GHA plugin implements `affected` and `inspect` projections.

**Tech Stack:** Rust, serde, erased-serde, clap

---

### Task 1: Create `crates/plugin` crate with Plugin trait and types

**Files:**
- Create: `crates/plugin/Cargo.toml`
- Create: `crates/plugin/README.md`
- Create: `crates/plugin/src/lib.rs`
- Create: `crates/plugin/src/traits.rs`
- Create: `crates/core/src/plugin_config.rs`
- Modify: `crates/core/src/lib.rs`
- [ ] **Step 1: Write test for PluginFeature defaults**

Create `crates/plugin/src/traits.rs` with just the test:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_feature_default_enabled() {
        let feature = PluginFeature {
            name: "mock-detection".to_string(),
            description: "Detect mock calls".to_string(),
            default_enabled: true,
        };
        assert_eq!(feature.name, "mock-detection");
        assert!(feature.default_enabled);
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p soll-plugin plugin_feature_default_enabled`
Expected: FAIL — crate does not exist yet.

- [ ] **Step 3: Create `Cargo.toml`**

```toml
[package]
name = "soll-plugin"
version = "0.1.0"
edition.workspace = true
license.workspace = true

[lints]
workspace = true

[dependencies]
soll-core = { path = "../core" }
soll-facts = { path = "../facts" }
soll-graph = { path = "../graph" }
erased-serde = "0.4"
serde = { version = "1", features = ["derive"] }
serde_json = "1"

[dev-dependencies]
```

- [ ] **Step 4: Create `src/lib.rs`**

```rust
//! Plugin system for composing fact collectors, reducers, and CLI projections.
//!
//! The [`Plugin`] trait groups related components into a single cohesive unit.
//! Plugins are compile-time Rust crates statically linked into the soll binary.
//! The [`PluginRegistry`] assembles fact collector registries and reducer
//! pipelines from all registered plugins.

pub mod traits;
```

- [ ] **Step 5: Implement `PluginFeature`, `ProjectionContext`, and `Plugin` trait**

Write `crates/plugin/src/traits.rs`:

```rust
//! Core trait and supporting types for the plugin system.
//!
//! [`Plugin`] is the extension point that groups related fact collectors,
//! reducers, and optional CLI projections into a single cohesive unit.

use std::collections::HashSet;
use std::path::Path;

use soll_core::{FileId, Interner};
use soll_facts::custom::traits::FactCollector;
use soll_facts::types::FactsMap;
use soll_graph::affected::AffectedSet;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
use soll_graph::types::ImportGraph;

/// A configurable feature within a plugin.
///
/// Each plugin declares zero or more features that can be individually
/// toggled via `soll.toml`. Features map to specific collectors or reducers
/// within the plugin.
#[derive(Debug, Clone)]
pub struct PluginFeature {
    /// Kebab-case name (e.g., "mock-detection").
    pub name: String,
    /// Human-readable description for diagnostics and docs.
    pub description: String,
    /// Whether this feature is enabled by default.
    pub default_enabled: bool,
}

/// Read-only context passed to projection functions.
///
/// Bundles the fully-built graph, optional affected set, facts, and interner
/// so projection functions can produce plugin-specific output without
/// re-running the pipeline.
pub struct ProjectionContext<'a> {
    /// The fully-built import graph.
    pub graph: &'a ImportGraph,
    /// The computed affected set (present for `affected` projections).
    pub affected: Option<&'a AffectedSet>,
    /// Per-file facts.
    pub facts: &'a FactsMap,
    /// String interner for resolving FileId/SymbolId to strings.
    pub interner: &'a Interner,
    /// The file being inspected (present for `inspect` projections).
    pub inspected_file: Option<FileId>,
    /// Workspace root path.
    pub root: &'a Path,
}

/// A compile-time plugin that groups related fact collectors, reducers,
/// and optional CLI projections into a single cohesive unit.
///
/// Plugins are registered with a [`super::registry::PluginRegistry`] at
/// pipeline construction time. The registry collects all components from
/// enabled plugins and assembles the fact collector registry and reducer
/// pipeline.
pub trait Plugin: Send + Sync + std::fmt::Debug {
    /// Unique kebab-case identifier used in config and CLI (e.g., "jest", "gha").
    fn name(&self) -> &str;

    /// Fact collectors this plugin contributes.
    ///
    /// Called once during pipeline construction. The `enabled` set contains
    /// the feature names that are active after applying config overrides.
    /// Return an empty vec if this plugin has no fact collectors or all
    /// collector features are disabled.
    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>>;

    /// Specifier reducers this plugin contributes.
    ///
    /// Each reducer is paired with a [`ReducerPhase`] indicating when it should
    /// run relative to core reducers. `Early` runs before `ExactMatchReducer`,
    /// `Late` runs after ExactMatch but before Workspace/TsconfigPaths.
    fn specifier_reducers(&self, enabled: &HashSet<String>) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)>;

    /// Graph reducers this plugin contributes.
    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>>;

    /// Enrichment reducers this plugin contributes.
    fn enrichment_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>>;

    /// Plugin-specific projection for `soll affected <plugin>`.
    ///
    /// Returns `None` if this plugin does not support affected projections.
    /// The returned value is type-erased via `erased_serde::Serialize` so
    /// the CLI can serialize it into the JSON envelope without knowing the
    /// concrete type.
    fn affected_projection(
        &self,
        _ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        None
    }

    /// Plugin-specific projection for `soll inspect <plugin>`.
    ///
    /// Returns `None` if this plugin does not support inspect projections.
    fn inspect_projection(
        &self,
        _ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        None
    }

    /// Declares configurable features within this plugin.
    ///
    /// Features default to enabled unless `default_enabled` is `false`.
    /// Config overrides in `soll.toml` can toggle individual features.
    fn features(&self) -> Vec<PluginFeature> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_feature_default_enabled() {
        let feature = PluginFeature {
            name: "mock-detection".to_string(),
            description: "Detect mock calls".to_string(),
            default_enabled: true,
        };
        assert_eq!(feature.name, "mock-detection");
        assert!(feature.default_enabled);
    }
}
```

- [ ] **Step 6: Create `crates/core/src/plugin_config.rs` and export from `lib.rs`**

Create `crates/core/src/plugin_config.rs`:

```rust
//! Configuration types for the plugin system.
//!
//! These live in soll-core so that [`SollConfig`] can own a [`PluginConfig`]
//! without creating a circular dependency with the plugin crate.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Top-level plugin configuration from `soll.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginConfig {
    /// Per-plugin settings keyed by plugin name.
    #[serde(flatten)]
    pub plugins: HashMap<String, PluginEntry>,
}

/// Configuration for a single plugin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PluginEntry {
    /// Simple enable/disable.
    Enabled(bool),
    /// Enable with feature overrides.
    Features(HashMap<String, bool>),
}

impl PluginEntry {
    /// Returns `true` if this entry enables the plugin.
    pub fn is_enabled(&self) -> bool {
        match self {
            PluginEntry::Enabled(v) => *v,
            PluginEntry::Features(_) => true,
        }
    }

    /// Returns the feature overrides, if any.
    pub fn feature_overrides(&self) -> Option<&HashMap<String, bool>> {
        match self {
            PluginEntry::Enabled(_) => None,
            PluginEntry::Features(m) => Some(m),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_entry_enabled_bool() {
        let entry = PluginEntry::Enabled(true);
        assert!(entry.is_enabled());
        assert!(entry.feature_overrides().is_none());

        let entry = PluginEntry::Enabled(false);
        assert!(!entry.is_enabled());
    }

    #[test]
    fn plugin_entry_features_implicitly_enabled() {
        let mut features = HashMap::new();
        features.insert("mock-detection".to_string(), false);
        let entry = PluginEntry::Features(features.clone());
        assert!(entry.is_enabled());
        assert_eq!(entry.feature_overrides(), Some(&features));
    }

    #[test]
    fn plugin_config_deserialize_toml() {
        let toml_str = r#"
jest = true
vitest = false

[gha]
"#;
        let config: PluginConfig = toml::from_str(toml_str).unwrap();
        assert!(config.plugins["jest"].is_enabled());
        assert!(!config.plugins["vitest"].is_enabled());
        assert!(config.plugins["gha"].is_enabled());
    }
}
```

Add `pub mod plugin_config;` to `crates/core/src/lib.rs`.

- [ ] **Step 7: Create README.md**

Write `crates/plugin/README.md`:

```markdown
# soll-plugin

Plugin system for composing fact collectors, reducers, and CLI projections.

## Why this crate exists

Groups related components (fact collectors, specifier/graph/enrichment reducers, CLI projections) into cohesive units called plugins. This replaces the previous approach of manually wiring individual collectors and reducers in `compose_pipeline()` and `FactCollectorRegistry::with_defaults()`.

## Architecture

- **`Plugin` trait** — extension point that declares what a plugin contributes.
- **`PluginRegistry`** — owns all registered plugins, builds fact registries and reducer pipelines.
- **`PluginConfig`** — `soll.toml` `[plugins]` section, per-plugin enable/disable and feature overrides.
- **Built-in plugins** — jest, vitest, bun, rust, php, kotlin, gha, dynamic-imports.

## Usage

```rust
use soll_plugin::registry::PluginRegistry;
use soll_plugin::builtins::default_plugins;

let registry = PluginRegistry::new()
    .with_defaults()
    .with_config(&plugin_config);

let fact_registry = registry.build_fact_registry();
let pipeline = registry.build_pipeline(&soll_config);
```

## Development

```bash
cargo nextest run -p soll-plugin
```
```

- [ ] **Step 8: Run tests to verify they pass**

Run: `cargo nextest run -p soll-plugin && cargo nextest run -p soll-core plugin_config`
Expected: PASS — 1 plugin test + 3 config tests.

- [ ] **Step 9: Commit**

```bash
git add crates/plugin/ crates/core/src/plugin_config.rs crates/core/src/lib.rs
git commit -m "feat(plugin): add Plugin trait, PluginFeature, ProjectionContext, and config types"
```

---

### Task 2: Implement `PluginRegistry`

**Files:**
- Create: `crates/plugin/src/registry.rs`
- Modify: `crates/plugin/src/lib.rs`

- [ ] **Step 1: Write tests for PluginRegistry**

Create `crates/plugin/src/registry.rs` with tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::plugin_config::{PluginConfig, PluginEntry};
    use crate::traits::{Plugin, PluginFeature, ProjectionContext};
    use soll_facts::custom::traits::FactCollector;
    use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};
    use std::collections::HashSet;

    /// Minimal test plugin for registry tests.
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
        fn specifier_reducers(&self, _enabled: &HashSet<String>) -> Vec<(crate::traits::ReducerPhase, Box<dyn SpecifierReducer>)> {
            vec![]
        }
        fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
            vec![]
        }
        fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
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
        let reg = PluginRegistry::new()
            .add(TestPlugin { name: "alpha" });
        assert!(reg.get("alpha").is_some());
        assert!(reg.get("nonexistent").is_none());
    }

    #[test]
    fn enabled_features_uses_defaults_when_no_config() {
        let reg = PluginRegistry::new()
            .add(TestPlugin { name: "alpha" });
        let features = reg.enabled_features("alpha");
        assert!(features.contains("feat-a"));
        assert!(!features.contains("feat-b"));
    }

    #[test]
    fn enabled_features_applies_overrides() {
        let mut overrides = std::collections::HashMap::new();
        overrides.insert("feat-a".to_string(), false);
        overrides.insert("feat-b".to_string(), true);
        let mut plugin_map = std::collections::HashMap::new();
        plugin_map.insert("alpha".to_string(), PluginEntry::Features(overrides));
        let config = PluginConfig { plugins: plugin_map };

        let reg = PluginRegistry::new()
            .add(TestPlugin { name: "alpha" })
            .with_config(&config);
        let features = reg.enabled_features("alpha");
        assert!(!features.contains("feat-a"));
        assert!(features.contains("feat-b"));
    }

    #[test]
    fn disabled_plugin_excluded_from_names() {
        let mut plugin_map = std::collections::HashMap::new();
        plugin_map.insert("alpha".to_string(), PluginEntry::Enabled(false));
        let config = PluginConfig { plugins: plugin_map };

        let reg = PluginRegistry::new()
            .add(TestPlugin { name: "alpha" })
            .add(TestPlugin { name: "beta" })
            .with_config(&config);
        let names = reg.enabled_names();
        assert_eq!(names, vec!["beta"]);
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-plugin registry`
Expected: FAIL — `PluginRegistry` not implemented.

- [ ] **Step 3: Implement `PluginRegistry`**

Write the implementation in `crates/plugin/src/registry.rs`:

```rust
//! Registry that owns and composes [`Plugin`] instances.
//!
//! The registry is the single composition point for the plugin pipeline.
//! It collects fact collectors and reducers from all enabled plugins and
//! builds the fact collector registry and reducer pipeline.

use std::collections::{HashMap, HashSet};

use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use soll_core::plugin_config::PluginConfig;
use crate::traits::Plugin;

/// Owns all registered plugins and assembles pipelines from them.
///
/// Build with [`PluginRegistry::new`], chain `.add()` calls, then apply
/// config via `.with_config()`. Use `build_fact_registry()` and
/// `build_reducers()` to extract components for the pipeline.
pub struct PluginRegistry {
    /// All registered plugins in insertion order.
    plugins: Vec<Box<dyn Plugin>>,
    /// Per-plugin feature overrides from config.
    overrides: HashMap<String, HashMap<String, bool>>,
    /// Plugins explicitly disabled by config.
    disabled: HashSet<String>,
}

impl PluginRegistry {
    /// Creates an empty registry with no plugins registered.
    pub fn new() -> Self {
        Self {
            plugins: Vec::new(),
            overrides: HashMap::new(),
            disabled: HashSet::new(),
        }
    }

    /// Registers a plugin and returns `self` for chaining.
    pub fn add(mut self, plugin: impl Plugin + 'static) -> Self {
        self.plugins.push(Box::new(plugin));
        self
    }

    /// Applies config overrides from `soll.toml` `[plugins]` section.
    ///
    /// Plugins explicitly set to `false` are disabled entirely.
    /// Feature tables override individual feature defaults within a plugin.
    pub fn with_config(mut self, config: &PluginConfig) -> Self {
        for (name, entry) in &config.plugins {
            if !entry.is_enabled() {
                self.disabled.insert(name.clone());
                continue;
            }
            if let Some(overrides) = entry.feature_overrides() {
                self.overrides.insert(name.clone(), overrides.clone());
            }
        }
        self
    }

    /// Returns the names of all registered plugins (including disabled ones).
    pub fn names(&self) -> Vec<&str> {
        self.plugins.iter().map(|p| p.name()).collect()
    }

    /// Returns the names of all enabled plugins.
    pub fn enabled_names(&self) -> Vec<&str> {
        self.plugins
            .iter()
            .filter(|p| !self.disabled.contains(p.name()))
            .map(|p| p.name())
            .collect()
    }

    /// Looks up a plugin by name. Returns `None` if not found.
    pub fn get(&self, name: &str) -> Option<&dyn Plugin> {
        self.plugins
            .iter()
            .find(|p| p.name() == name)
            .map(|p| p.as_ref())
    }

    /// Computes the effective enabled feature set for a plugin.
    ///
    /// Starts from the plugin's declared feature defaults, then applies
    /// any overrides from config.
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

    /// Builds a `FactCollectorRegistry` from all enabled plugins.
    ///
    /// Iterates enabled plugins in registration order, calls
    /// `fact_collectors()` with the effective feature set, and adds
    /// all returned collectors to the registry.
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

    /// Collects early-phase specifier reducers from all enabled plugins.
    ///
    /// Early reducers run before `ExactMatchReducer` — typically language-specific
    /// resolvers (Kotlin, PHP, Rust, GHA).
    pub fn early_specifier_reducers(&self) -> Vec<Box<dyn SpecifierReducer>> {
        self.collect_specifier_reducers(crate::traits::ReducerPhase::Early)
    }

    /// Collects late-phase specifier reducers from all enabled plugins.
    ///
    /// Late reducers run after ExactMatch but before Workspace/TsconfigPaths —
    /// typically framework aliases (VitestAlias).
    pub fn late_specifier_reducers(&self) -> Vec<Box<dyn SpecifierReducer>> {
        self.collect_specifier_reducers(crate::traits::ReducerPhase::Late)
    }

    /// Internal helper to collect specifier reducers for a given phase.
    fn collect_specifier_reducers(&self, phase: crate::traits::ReducerPhase) -> Vec<Box<dyn SpecifierReducer>> {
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

    /// Collects graph reducers from all enabled plugins.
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

    /// Collects enrichment reducers from all enabled plugins.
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
}

impl Default for PluginRegistry {
    fn default() -> Self {
        Self::new()
    }
}
```

- [ ] **Step 4: Add `add_boxed` to `FactCollectorRegistry`**

In `crates/facts/src/custom/registry.rs`, add a method to accept `Box<dyn FactCollector>` directly (the existing `add` method takes `impl FactCollector + 'static`):

```rust
/// Appends a boxed collector to the registry and returns `self` for chaining.
///
/// This variant accepts a pre-boxed trait object, used by [`PluginRegistry`]
/// when assembling collectors from multiple plugins.
pub fn add_boxed(mut self, collector: Box<dyn FactCollector>) -> Self {
    self.collectors.push(collector);
    self
}
```

- [ ] **Step 5: Update `crates/plugin/src/lib.rs`**

```rust
//! Plugin system for composing fact collectors, reducers, and CLI projections.
//!
//! The [`Plugin`] trait groups related components into a single cohesive unit.
//! Plugins are compile-time Rust crates statically linked into the soll binary.
//! The [`PluginRegistry`] assembles fact collector registries and reducer
//! pipelines from all registered plugins.

pub mod config;
pub mod registry;
pub mod traits;
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p soll-plugin`
Expected: PASS — all registry tests pass.

- [ ] **Step 7: Commit**

```bash
git add crates/plugin/ crates/facts/src/custom/registry.rs
git commit -m "feat(plugin): add PluginRegistry with config overrides and pipeline assembly"
```

---

### Task 3: Implement built-in plugins (jest, vitest, bun, dynamic-imports)

**Files:**
- Create: `crates/plugin/src/builtins/mod.rs`
- Create: `crates/plugin/src/builtins/jest.rs`
- Create: `crates/plugin/src/builtins/vitest.rs`
- Create: `crates/plugin/src/builtins/bun.rs`
- Create: `crates/plugin/src/builtins/dynamic_imports.rs`
- Modify: `crates/plugin/src/lib.rs`

- [ ] **Step 1: Write tests for Jest plugin**

Create `crates/plugin/src/builtins/jest.rs` with tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn jest_plugin_name() {
        let plugin = JestPlugin;
        assert_eq!(plugin.name(), "jest");
    }

    #[test]
    fn jest_plugin_features() {
        let plugin = JestPlugin;
        let features = plugin.features();
        assert_eq!(features.len(), 2);
        assert_eq!(features[0].name, "mock-detection");
        assert!(features[0].default_enabled);
        assert_eq!(features[1].name, "config-resolution");
        assert!(features[1].default_enabled);
    }

    #[test]
    fn jest_plugin_all_features_enabled() {
        let plugin = JestPlugin;
        let enabled: HashSet<String> = ["mock-detection", "config-resolution"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let collectors = plugin.fact_collectors(&enabled);
        assert_eq!(collectors.len(), 2); // JestMockCollector + JestConfigCollector
        let graph_reducers = plugin.graph_reducers(&enabled);
        assert_eq!(graph_reducers.len(), 1); // JestConfigReducer
    }

    #[test]
    fn jest_plugin_mock_disabled() {
        let plugin = JestPlugin;
        let enabled: HashSet<String> = ["config-resolution"].iter().map(|s| s.to_string()).collect();
        let collectors = plugin.fact_collectors(&enabled);
        assert_eq!(collectors.len(), 1); // Only JestConfigCollector
    }

    #[test]
    fn jest_plugin_no_projections() {
        let plugin = JestPlugin;
        // affected_projection and inspect_projection use default impl (None)
        // No assertion needed — the default trait methods return None.
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-plugin jest_plugin`
Expected: FAIL — `JestPlugin` not implemented.

- [ ] **Step 3: Implement Jest plugin**

Write `crates/plugin/src/builtins/jest.rs`:

```rust
//! Jest plugin — groups Jest-related fact collectors and reducers.
//!
//! Components:
//! - `JestMockCollector` — detects `jest.mock()` calls (feature: `mock-detection`)
//! - `JestConfigCollector` — extracts Jest config (feature: `config-resolution`)
//! - `JestConfigReducer` — wires Jest config files into the graph (feature: `config-resolution`)

use std::collections::HashSet;

use soll_facts::custom::jest_config::JestConfigCollector;
use soll_facts::custom::jest_mock::JestMockCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::jest_config::JestConfigReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature};

/// Jest test framework plugin.
///
/// Groups `jest.mock()` detection, Jest config extraction, and Jest config
/// graph wiring into a single plugin with two toggleable features.
#[derive(Debug)]
pub struct JestPlugin;

impl Plugin for JestPlugin {
    fn name(&self) -> &str {
        "jest"
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("mock-detection") {
            collectors.push(Box::new(JestMockCollector::new()));
        }
        if enabled.contains("config-resolution") {
            collectors.push(Box::new(JestConfigCollector::new()));
        }
        collectors
    }

    fn specifier_reducers(&self, _enabled: &HashSet<String>) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        let mut reducers: Vec<Box<dyn GraphReducer>> = Vec::new();
        if enabled.contains("config-resolution") {
            reducers.push(Box::new(JestConfigReducer::new()));
        }
        reducers
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "mock-detection".to_string(),
                description: "Detect jest.mock() calls and sever mocked import edges".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "config-resolution".to_string(),
                description: "Extract and wire Jest config files into the graph".to_string(),
                default_enabled: true,
            },
        ]
    }
}
```

- [ ] **Step 4: Implement Vitest, Bun, and dynamic-imports plugins**

Write `crates/plugin/src/builtins/vitest.rs`:

```rust
//! Vitest plugin — groups Vitest-related fact collectors and reducers.

use std::collections::HashSet;

use soll_facts::custom::traits::FactCollector;
use soll_facts::custom::vitest_config::VitestConfigCollector;
use soll_facts::custom::vitest_in_source::VitestInSourceCollector;
use soll_facts::custom::vitest_mock::VitestMockCollector;
use soll_graph::reducer::builtins::vitest_alias::VitestAliasReducer;
use soll_graph::reducer::builtins::vitest_config::VitestConfigReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature};

/// Vitest test framework plugin.
#[derive(Debug)]
pub struct VitestPlugin;

impl Plugin for VitestPlugin {
    fn name(&self) -> &str {
        "vitest"
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("config-resolution") {
            collectors.push(Box::new(VitestConfigCollector::new()));
        }
        if enabled.contains("mock-detection") {
            collectors.push(Box::new(VitestMockCollector::new()));
        }
        if enabled.contains("in-source-testing") {
            collectors.push(Box::new(VitestInSourceCollector::new()));
        }
        collectors
    }

    fn specifier_reducers(&self, enabled: &HashSet<String>) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        let mut reducers = Vec::new();
        if enabled.contains("alias-resolution") {
            reducers.push((ReducerPhase::Late, Box::new(VitestAliasReducer) as Box<dyn SpecifierReducer>));
        }
        reducers
    }

    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        let mut reducers: Vec<Box<dyn GraphReducer>> = Vec::new();
        if enabled.contains("config-resolution") {
            reducers.push(Box::new(VitestConfigReducer::new()));
        }
        reducers
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "mock-detection".to_string(),
                description: "Detect vi.mock() calls".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "config-resolution".to_string(),
                description: "Extract and wire Vitest config files into the graph".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "alias-resolution".to_string(),
                description: "Resolve Vitest path aliases from config".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "in-source-testing".to_string(),
                description: "Detect import.meta.vitest in-source test blocks".to_string(),
                default_enabled: true,
            },
        ]
    }
}
```

Write `crates/plugin/src/builtins/bun.rs`:

```rust
//! Bun plugin — groups Bun-related fact collectors and reducers.

use std::collections::HashSet;

use soll_facts::custom::bun_config::BunConfigCollector;
use soll_facts::custom::bun_mock::BunMockCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::bun_config::BunConfigReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature};

/// Bun runtime plugin.
#[derive(Debug)]
pub struct BunPlugin;

impl Plugin for BunPlugin {
    fn name(&self) -> &str {
        "bun"
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("config-resolution") {
            collectors.push(Box::new(BunConfigCollector::new()));
        }
        if enabled.contains("mock-detection") {
            collectors.push(Box::new(BunMockCollector::new()));
        }
        collectors
    }

    fn specifier_reducers(&self, _enabled: &HashSet<String>) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    fn graph_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        let mut reducers: Vec<Box<dyn GraphReducer>> = Vec::new();
        if enabled.contains("config-resolution") {
            reducers.push(Box::new(BunConfigReducer::new()));
        }
        reducers
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "mock-detection".to_string(),
                description: "Detect mock.module() calls".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "config-resolution".to_string(),
                description: "Extract and wire bunfig.toml into the graph".to_string(),
                default_enabled: true,
            },
        ]
    }
}
```

Write `crates/plugin/src/builtins/dynamic_imports.rs`:

```rust
//! Dynamic imports plugin — detects runtime import patterns.

use std::collections::HashSet;

use soll_facts::custom::dynamic_require::DynamicRequireCollector;
use soll_facts::custom::react_lazy::ReactLazyCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature};

/// Dynamic imports plugin — detects `require()` and `React.lazy()` patterns.
#[derive(Debug)]
pub struct DynamicImportsPlugin;

impl Plugin for DynamicImportsPlugin {
    fn name(&self) -> &str {
        "dynamic-imports"
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("require-detection") {
            collectors.push(Box::new(DynamicRequireCollector::new()));
        }
        if enabled.contains("lazy-detection") {
            collectors.push(Box::new(ReactLazyCollector::new()));
        }
        collectors
    }

    fn specifier_reducers(&self, _enabled: &HashSet<String>) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![]
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "require-detection".to_string(),
                description: "Detect require() calls".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "lazy-detection".to_string(),
                description: "Detect React.lazy() and dynamic import() expressions".to_string(),
                default_enabled: true,
            },
        ]
    }
}
```

- [ ] **Step 5: Create `builtins/mod.rs`**

```rust
//! Built-in plugins that ship with soll.
//!
//! Each module implements a [`Plugin`] for a specific language or framework.
//! [`default_plugins`] returns all built-in plugins for registration.

pub mod bun;
pub mod dynamic_imports;
pub mod jest;
pub mod vitest;

use crate::traits::Plugin;

/// Returns all built-in plugins in the standard registration order.
///
/// The order matches the previous `FactCollectorRegistry::with_defaults()`
/// and `compose_pipeline()` ordering to maintain behavioral equivalence.
pub fn default_plugins() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(jest::JestPlugin),
        Box::new(vitest::VitestPlugin),
        Box::new(bun::BunPlugin),
        Box::new(dynamic_imports::DynamicImportsPlugin),
    ]
}
```

- [ ] **Step 6: Update `lib.rs`**

```rust
//! Plugin system for composing fact collectors, reducers, and CLI projections.
//!
//! The [`Plugin`] trait groups related components into a single cohesive unit.
//! Plugins are compile-time Rust crates statically linked into the soll binary.
//! The [`PluginRegistry`] assembles fact collector registries and reducer
//! pipelines from all registered plugins.

pub mod builtins;
pub mod registry;
pub mod traits;
```

- [ ] **Step 7: Run tests to verify they pass**

Run: `cargo nextest run -p soll-plugin`
Expected: PASS.

- [ ] **Step 8: Commit**

```bash
git add crates/plugin/
git commit -m "feat(plugin): add jest, vitest, bun, and dynamic-imports built-in plugins"
```

---

### Task 4: Implement built-in plugins (rust, php, kotlin, gha)

**Files:**
- Create: `crates/plugin/src/builtins/rust.rs`
- Create: `crates/plugin/src/builtins/php.rs`
- Create: `crates/plugin/src/builtins/kotlin.rs`
- Create: `crates/plugin/src/builtins/gha.rs`
- Modify: `crates/plugin/src/builtins/mod.rs`

- [ ] **Step 1: Write tests for Rust plugin**

Create `crates/plugin/src/builtins/rust.rs` with tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn rust_plugin_name() {
        assert_eq!(RustPlugin.name(), "rust");
    }

    #[test]
    fn rust_plugin_all_features() {
        let enabled: HashSet<String> = [
            "cfg-propagation", "test-detection", "macro-use",
            "visibility", "test-filters",
        ].iter().map(|s| s.to_string()).collect();
        let collectors = RustPlugin.fact_collectors(&enabled);
        assert_eq!(collectors.len(), 4);
        let spec_reducers = RustPlugin.specifier_reducers(&enabled);
        assert_eq!(spec_reducers.len(), 1);
        let enrich_reducers = RustPlugin.enrichment_reducers(&enabled);
        assert_eq!(enrich_reducers.len(), 1);
    }

    #[test]
    fn rust_plugin_test_filters_disabled() {
        let enabled: HashSet<String> = [
            "cfg-propagation", "test-detection", "macro-use", "visibility",
        ].iter().map(|s| s.to_string()).collect();
        let enrich_reducers = RustPlugin.enrichment_reducers(&enabled);
        assert_eq!(enrich_reducers.len(), 0);
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-plugin rust_plugin`
Expected: FAIL.

- [ ] **Step 3: Implement Rust, PHP, Kotlin, and GHA plugins**

Write `crates/plugin/src/builtins/rust.rs`:

```rust
//! Rust language plugin — groups Rust-specific fact collectors and reducers.

use std::collections::HashSet;

use soll_facts::custom::rust_cfg::RustCfgCollector;
use soll_facts::custom::rust_macro_use::RustMacroUseCollector;
use soll_facts::custom::rust_test::RustTestDetector;
use soll_facts::custom::rust_visibility::RustVisibilityCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::rust::RustReducer;
use soll_graph::reducer::builtins::rust_test_filter::RustTestFilterEnricher;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature};

/// Rust language plugin.
#[derive(Debug)]
pub struct RustPlugin;

impl Plugin for RustPlugin {
    fn name(&self) -> &str {
        "rust"
    }

    fn fact_collectors(&self, enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        let mut collectors: Vec<Box<dyn FactCollector>> = Vec::new();
        if enabled.contains("cfg-propagation") {
            collectors.push(Box::new(RustCfgCollector::new()));
        }
        if enabled.contains("test-detection") {
            collectors.push(Box::new(RustTestDetector::new()));
        }
        if enabled.contains("macro-use") {
            collectors.push(Box::new(RustMacroUseCollector::new()));
        }
        if enabled.contains("visibility") {
            collectors.push(Box::new(RustVisibilityCollector::new()));
        }
        collectors
    }

    fn specifier_reducers(&self, _enabled: &HashSet<String>) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![(ReducerPhase::Early, Box::new(RustReducer::new()))]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![]
    }

    fn enrichment_reducers(&self, enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        let mut reducers: Vec<Box<dyn EnrichmentReducer>> = Vec::new();
        if enabled.contains("test-filters") {
            reducers.push(Box::new(RustTestFilterEnricher::new()));
        }
        reducers
    }

    fn features(&self) -> Vec<PluginFeature> {
        vec![
            PluginFeature {
                name: "cfg-propagation".to_string(),
                description: "Propagate #[cfg(test)] to block-level imports".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "test-detection".to_string(),
                description: "Detect #[cfg(test)] mod blocks and #[test] functions".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "macro-use".to_string(),
                description: "Detect #[macro_use] on mod and extern crate items".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "visibility".to_string(),
                description: "Extract visibility modifiers from nested module bodies".to_string(),
                default_enabled: true,
            },
            PluginFeature {
                name: "test-filters".to_string(),
                description: "Enrich graph with nextest filter expressions".to_string(),
                default_enabled: true,
            },
        ]
    }
}
```

Write `crates/plugin/src/builtins/php.rs`:

```rust
//! PHP language plugin.

use std::collections::HashSet;

use soll_facts::custom::php_exports::PhpExportCollector;
use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::php::PhpReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature};

/// PHP language plugin.
#[derive(Debug)]
pub struct PhpPlugin;

impl Plugin for PhpPlugin {
    fn name(&self) -> &str {
        "php"
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![Box::new(PhpExportCollector::new())]
    }

    fn specifier_reducers(&self, _enabled: &HashSet<String>) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![(ReducerPhase::Early, Box::new(PhpReducer::new()))]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![]
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }
}
```

Write `crates/plugin/src/builtins/kotlin.rs`:

```rust
//! Kotlin language plugin.

use std::collections::HashSet;

use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::kotlin::KotlinReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature};

/// Kotlin language plugin.
#[derive(Debug)]
pub struct KotlinPlugin;

impl Plugin for KotlinPlugin {
    fn name(&self) -> &str {
        "kotlin"
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![]
    }

    fn specifier_reducers(&self, _enabled: &HashSet<String>) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![(ReducerPhase::Early, Box::new(KotlinReducer::new()))]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![]
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }
}
```

Write `crates/plugin/src/builtins/gha.rs`:

```rust
//! GitHub Actions plugin — GHA specifier resolution and CLI projections.

use std::collections::HashSet;

use soll_facts::custom::traits::FactCollector;
use soll_graph::reducer::builtins::gha::GhaReducer;
use soll_graph::reducer::traits::{EnrichmentReducer, GraphReducer, SpecifierReducer};

use crate::traits::{Plugin, PluginFeature};

/// GitHub Actions plugin.
///
/// Provides GHA specifier resolution and `affected`/`inspect` projections
/// that present data in terms of CI jobs rather than files.
#[derive(Debug)]
pub struct GhaPlugin;

impl Plugin for GhaPlugin {
    fn name(&self) -> &str {
        "gha"
    }

    fn fact_collectors(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn FactCollector>> {
        vec![]
    }

    fn specifier_reducers(&self, _enabled: &HashSet<String>) -> Vec<(ReducerPhase, Box<dyn SpecifierReducer>)> {
        vec![(ReducerPhase::Early, Box::new(GhaReducer))]
    }

    fn graph_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn GraphReducer>> {
        vec![]
    }

    fn enrichment_reducers(&self, _enabled: &HashSet<String>) -> Vec<Box<dyn EnrichmentReducer>> {
        vec![]
    }
}
```

- [ ] **Step 4: Update `builtins/mod.rs` with all plugins**

```rust
//! Built-in plugins that ship with soll.

pub mod bun;
pub mod dynamic_imports;
pub mod gha;
pub mod jest;
pub mod kotlin;
pub mod php;
pub mod rust;
pub mod vitest;

use crate::traits::Plugin;

/// Returns all built-in plugins in the standard registration order.
///
/// Language-specific plugins (kotlin, php, rust, gha) are registered first
/// because their specifier reducers must run before framework-specific ones.
/// This matches the previous `compose_pipeline()` ordering.
pub fn default_plugins() -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(kotlin::KotlinPlugin),
        Box::new(php::PhpPlugin),
        Box::new(rust::RustPlugin),
        Box::new(gha::GhaPlugin),
        Box::new(jest::JestPlugin),
        Box::new(vitest::VitestPlugin),
        Box::new(bun::BunPlugin),
        Box::new(dynamic_imports::DynamicImportsPlugin),
    ]
}
```

- [ ] **Step 5: Add `with_defaults()` convenience to `PluginRegistry`**

In `crates/plugin/src/registry.rs`, add:

```rust
/// Registers all built-in plugins and returns `self` for chaining.
pub fn with_defaults(mut self) -> Self {
    for plugin in crate::builtins::default_plugins() {
        self.plugins.push(plugin);
    }
    self
}
```

- [ ] **Step 6: Run tests to verify they pass**

Run: `cargo nextest run -p soll-plugin`
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add crates/plugin/
git commit -m "feat(plugin): add rust, php, kotlin, and gha built-in plugins"
```

---

### Task 5: Add `[plugins]` field to `SollConfig`

**Files:**
- Modify: `crates/core/src/config.rs`

The `PluginConfig` and `PluginEntry` types already exist in `crates/core/src/plugin_config.rs` from Task 1. This task wires them into `SollConfig`.

- [ ] **Step 1: Write test for plugin config in SollConfig**

Add to `crates/core/src/config.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_with_plugins_section_deserializes() {
        let toml_str = r#"
[resolve]
file-relative = true

[plugins]
jest = true
vitest = false

[plugins.gha]
"#;
        let config = SollConfig::from_toml(toml_str).unwrap();
        assert!(config.resolve.file_relative);
        assert!(config.plugins.plugins.contains_key("jest"));
        assert!(!config.plugins.plugins["vitest"].is_enabled());
        assert!(config.plugins.plugins["gha"].is_enabled());
    }

    #[test]
    fn config_without_plugins_section_uses_empty_default() {
        let toml_str = r#"
[resolve]
file-relative = true
"#;
        let config = SollConfig::from_toml(toml_str).unwrap();
        assert!(config.plugins.plugins.is_empty());
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-core config_with_plugins`
Expected: FAIL — `plugins` field not on `SollConfig`.

- [ ] **Step 3: Add `plugins` field to `SollConfig`**

In `crates/core/src/config.rs`, add:

```rust
use crate::plugin_config::PluginConfig;
```

And add the field to `SollConfig`:

```rust
pub struct SollConfig {
    #[serde(default)]
    pub resolve: ResolveConfig,
    #[serde(default)]
    pub analysis: AnalysisConfig,
    #[serde(default)]
    pub cache: CacheConfig,
    /// Plugin configuration.
    #[serde(default)]
    pub plugins: PluginConfig,
}
```

Update `core_only()` and `all_provisions()` to include `plugins: PluginConfig::default()`.

Add `pub mod plugin_config;` to `crates/core/src/lib.rs`.

Note: Remove `deny_unknown_fields` from `SollConfig` since plugin config uses `#[serde(flatten)]` which is incompatible with it. The `[plugins]` sub-tables have arbitrary keys (plugin names) which would fail strict validation. Keep `deny_unknown_fields` on `ResolveConfig`, `AnalysisConfig`, and `CacheConfig`.

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo nextest run -p soll-core config_with_plugins`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/core/src/config.rs
git commit -m "feat(core): add [plugins] section to SollConfig"
```

---

### Task 6: Refactor `compose_pipeline()` to use `PluginRegistry`

**Files:**
- Modify: `crates/graph/src/compose.rs`
- Modify: `crates/graph/Cargo.toml`

- [ ] **Step 1: Write test for plugin-based pipeline composition**

Add to `crates/graph/src/compose.rs`:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use soll_core::config::SollConfig;
    use soll_plugin::registry::PluginRegistry;

    #[test]
    fn compose_pipeline_with_registry_includes_plugin_reducers() {
        let config = SollConfig::default();
        let registry = PluginRegistry::new().with_defaults();
        let pipeline = compose_pipeline(&config, &registry);
        let names: Vec<&str> = pipeline.specifier_reducer_names().collect();
        // Core reducers + plugin reducers
        assert!(names.contains(&"ExactMatch"));
        assert!(names.contains(&"Kotlin"));
        assert!(names.contains(&"Rust"));
        assert!(names.contains(&"Gha"));
    }
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest run -p soll-graph compose_pipeline_with_registry`
Expected: FAIL — `compose_pipeline` doesn't accept `&PluginRegistry`.

- [ ] **Step 3: Refactor `compose_pipeline` to accept `PluginRegistry`**

Update `crates/graph/Cargo.toml` to add `soll-plugin` dependency:

```toml
soll-plugin = { path = "../plugin" }
```

Rewrite `crates/graph/src/compose.rs`. **Critical ordering note**: the old pipeline placed VitestAliasReducer *after* ExactMatch but *before* WorkspaceReducer. Plugin specifier reducers are now split into two groups via a `ReducerPhase` enum on each reducer:

First, add a `phase` method to the `Plugin` trait's specifier reducer contract. The simplest approach: `PluginRegistry` exposes two methods — `early_specifier_reducers()` (language-specific, run before ExactMatch) and `late_specifier_reducers()` (framework aliases, run after ExactMatch but before Workspace/TsconfigPaths). Each plugin's `specifier_reducers` returns `(ReducerPhase, Box<dyn SpecifierReducer>)` tuples.

Add to `crates/plugin/src/traits.rs`:

```rust
/// When a plugin's specifier reducer should run relative to core reducers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReducerPhase {
    /// Before ExactMatchReducer — for language-specific resolvers (Kotlin, PHP, Rust, GHA).
    Early,
    /// After ExactMatch but before Workspace/TsconfigPaths — for framework aliases (VitestAlias).
    Late,
}
```

Change `Plugin::specifier_reducers` return type to `Vec<(ReducerPhase, Box<dyn SpecifierReducer>)>`.

Add to `PluginRegistry`:

```rust
pub fn early_specifier_reducers(&self) -> Vec<Box<dyn SpecifierReducer>> { /* filter Early */ }
pub fn late_specifier_reducers(&self) -> Vec<Box<dyn SpecifierReducer>> { /* filter Late */ }
```

Then `compose_pipeline` becomes:

```rust
pub fn compose_pipeline(config: &SollConfig, registry: &PluginRegistry) -> Pipeline {
    let mut p = Pipeline::new();

    // 1. Plugin early specifier reducers (language-specific: Kotlin, PHP, Rust, GHA).
    for reducer in registry.early_specifier_reducers() {
        p = p.add_specifier_reducer_boxed(reducer);
    }

    // 2. Core specifier reducers.
    p = p.add_specifier_reducer(ExactMatchReducer);
    if config.resolve.file_relative {
        p = p.add_specifier_reducer(FileRelativeReducer);
        p = p.add_specifier_reducer(ExtensionProbeReducer::new());
    }
    if config.resolve.package_manager {
        p = p.add_specifier_reducer(PackageManagerReducer::new());
    }

    // 3. Plugin late specifier reducers (framework aliases: VitestAlias).
    for reducer in registry.late_specifier_reducers() {
        p = p.add_specifier_reducer_boxed(reducer);
    }

    // 4. Core workspace/tsconfig reducers (after aliases).
    if config.resolve.workspaces {
        p = p.add_specifier_reducer(WorkspaceReducer::new());
    }
    if config.resolve.tsconfig_paths {
        p = p.add_specifier_reducer(TsconfigPathsReducer::new());
    }

    // 5. Plugin graph reducers.
    for reducer in registry.graph_reducers() {
        p = p.add_graph_reducer_boxed(reducer);
    }

    // 6. Core enrichment reducers.
    if config.analysis.barrels {
        p = p.add_enrichment_reducer(BarrelClassifierReducer::new());
    }

    // 7. Plugin enrichment reducers.
    for reducer in registry.enrichment_reducers() {
        p = p.add_enrichment_reducer_boxed(reducer);
    }

    p
}
```

- [ ] **Step 4: Add `_boxed` methods to `Pipeline`**

In `crates/graph/src/reducer/pipeline.rs`, add:

```rust
/// Add a pre-boxed specifier reducer to the pipeline.
pub fn add_specifier_reducer_boxed(mut self, reducer: Box<dyn SpecifierReducer>) -> Self {
    self.specifier_reducers.push(reducer);
    self
}

/// Add a pre-boxed graph reducer to the pipeline.
pub fn add_graph_reducer_boxed(mut self, reducer: Box<dyn GraphReducer>) -> Self {
    self.graph_reducers.push(reducer);
    self
}

/// Add a pre-boxed enrichment reducer to the pipeline.
pub fn add_enrichment_reducer_boxed(mut self, reducer: Box<dyn EnrichmentReducer>) -> Self {
    self.enrichment_reducers.push(reducer);
    self
}
```

- [ ] **Step 5: Run tests to verify they pass**

Run: `cargo nextest run -p soll-graph compose_pipeline`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/graph/ crates/plugin/
git commit -m "refactor(graph): compose_pipeline accepts PluginRegistry for reducer assembly"
```

---

### Task 7: Refactor CLI to use `PluginRegistry`

**Files:**
- Modify: `crates/cli/src/main.rs`
- Modify: `crates/cli/src/graph_builder.rs`
- Modify: `crates/cli/Cargo.toml`

- [ ] **Step 1: Add soll-plugin dependency to CLI**

In `crates/cli/Cargo.toml`, add:

```toml
soll-plugin = { path = "../plugin" }
erased-serde = "0.4"
```

- [ ] **Step 2: Refactor `build_registry_from_flag` to use `PluginRegistry`**

In `crates/cli/src/main.rs`, replace the `build_registry_from_flag` function. The `PluginRegistry` now builds the `FactCollectorRegistry`. The `--collectors` flag is deprecated — a new `--plugin` flag provides fine-grained control.

For backwards compatibility, keep `--collectors` working by mapping collector names to plugin feature toggles. For now, the simplest approach: build a `PluginRegistry::new().with_defaults()` and optionally apply a `PluginConfig` derived from `--collectors` or `--plugin` flags, then derive the `FactCollectorRegistry` from it.

Update `GraphBuildOptions` in `crates/cli/src/graph_builder.rs` to accept a `PluginRegistry` instead of a `FactCollectorRegistry`:

```rust
pub struct GraphBuildOptions<'a> {
    pub vfs: &'a dyn Vfs,
    pub plugin_registry: &'a PluginRegistry,
    pub git_cache: Option<GitCache>,
    pub config: SollConfig,
}
```

Then in `build_graph` and `build_graph_with_mode`, derive the `FactCollectorRegistry` from `opts.plugin_registry.build_fact_registry()` and pass `opts.plugin_registry` to `compose_pipeline()`.

- [ ] **Step 3: Update `run_affected` and `run_inspect`**

Replace the per-function `build_registry_from_flag` calls with:

```rust
let plugin_registry = PluginRegistry::new()
    .with_defaults()
    .with_config(&config.plugins);
```

Pass `&plugin_registry` into `GraphBuildOptions`.

- [ ] **Step 4: Run `cargo xtask verify`**

Run: `cargo xtask verify`
Expected: PASS — all existing tests continue to work with the plugin-based pipeline.

- [ ] **Step 5: Commit**

```bash
git add crates/cli/ crates/graph/
git commit -m "refactor(cli): use PluginRegistry for fact and reducer assembly"
```

---

### Task 8: Add plugin projection dispatch to CLI

**Files:**
- Modify: `crates/cli/src/main.rs`

- [ ] **Step 1: Write integration test for `soll affected gha`**

Create a test in `crates/integration-tests/` that runs `soll affected gha` on a repo with a GHA workflow and verifies the output contains a `jobs` array. (Exact test depends on the integration test harness — follow existing patterns in `crates/integration-tests/`.)

- [ ] **Step 2: Add optional `plugin` positional arg to `AffectedArgs` and `InspectArgs`**

In `crates/cli/src/main.rs`:

```rust
#[derive(Args, Debug)]
struct AffectedArgs {
    /// Plugin projection name (e.g., "gha").
    #[arg(value_name = "PLUGIN")]
    plugin: Option<String>,
    // ... existing fields unchanged ...
}
```

Same for `InspectArgs`:

```rust
#[derive(Args, Debug)]
struct InspectArgs {
    /// Plugin projection name. When provided, runs the plugin's inspect
    /// projection instead of the file-level inspect.
    #[arg(value_name = "PLUGIN_OR_FILE")]
    file_or_plugin: String,
    // ... existing fields unchanged ...
}
```

Note: For `inspect`, the first positional arg can be either a file path or a plugin name. Disambiguate by checking if a plugin with that name exists in the registry. If not, treat it as a file path (existing behavior).

- [ ] **Step 3: Add projection dispatch to `run_affected`**

After computing the affected set, check `args.plugin`:

```rust
if let Some(plugin_name) = &args.plugin {
    let plugin = plugin_registry.get(plugin_name).ok_or_else(|| {
        format!("unknown plugin '{}'. Available: {}", plugin_name, plugin_registry.enabled_names().join(", "))
    })?;
    let projection_ctx = soll_plugin::traits::ProjectionContext {
        graph,
        affected: Some(&affected),
        facts: &build_result.facts,
        interner,
        inspected_file: None,
        root: &graph_input.root,
    };
    match plugin.affected_projection(&projection_ctx) {
        Some(data) => {
            // Serialize the type-erased data into the envelope.
            let json_value = serde_json::to_value(&data).map_err(|e| e.to_string())?;
            let response = serde_json::json!({
                "ok": true,
                "data": json_value,
                "errors": errors,
                "timing": timing_to_output(&timing, affected_ms),
            });
            println!("{}", serde_json::to_string(&response).unwrap());
        }
        None => {
            return Err(format!("plugin '{}' does not support affected projections", plugin_name));
        }
    }
    if let Some(handle) = flush_handle {
        let _ = handle.join();
    }
    return Ok(0);
}
```

- [ ] **Step 4: Add projection dispatch to `run_inspect`**

Similarly, check if the first positional arg is a plugin name. If it is and the plugin has an inspect projection, run it. Otherwise, treat as file path.

- [ ] **Step 5: Run `cargo xtask verify`**

Run: `cargo xtask verify`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add crates/cli/
git commit -m "feat(cli): add plugin projection dispatch for soll affected/inspect <plugin>"
```

---

### Task 9: Implement GHA projections

**Files:**
- Modify: `crates/plugin/src/builtins/gha.rs`

- [ ] **Step 1: Write tests for GHA affected projection**

In `crates/plugin/src/builtins/gha.rs`, add tests:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use soll_core::gha::{GhaJobInfo, GHA_JOB_KEY};
    use soll_core::{Interner, FileId, Annotations};
    use soll_graph::types::{ImportGraph, FileNode};
    use soll_graph::affected::AffectedSet;
    use soll_facts::types::FactsMap;
    use crate::traits::ProjectionContext;
    use std::path::Path;

    fn make_job_node(graph: &mut ImportGraph, interner: &mut Interner, workflow: &str, job: &str, needs: Vec<String>) -> FileId {
        let path = format!("{workflow}#{job}");
        let id = FileId::new(interner.intern(&path));
        let mut annotations = Annotations::new();
        annotations.set(GHA_JOB_KEY, &GhaJobInfo {
            job_key: job.to_owned(),
            workflow: workflow.to_owned(),
            needs,
        });
        graph.add_node(FileNode {
            file_id: id,
            path: path.into(),
            annotations,
        });
        id
    }

    #[test]
    fn gha_affected_projection_returns_affected_jobs() {
        let mut interner = Interner::new();
        let mut graph = ImportGraph::new();
        let build_id = make_job_node(&mut graph, &mut interner, ".github/workflows/ci.yml", "build", vec![]);
        let test_id = make_job_node(&mut graph, &mut interner, ".github/workflows/ci.yml", "test", vec!["build".to_string()]);

        let affected = AffectedSet::compute(&[build_id, test_id], &graph);
        let facts = FactsMap::new();

        let ctx = ProjectionContext {
            graph: &graph,
            affected: Some(&affected),
            facts: &facts,
            interner: &interner,
            inspected_file: None,
            root: Path::new("/tmp"),
        };

        let plugin = GhaPlugin;
        let projection = plugin.affected_projection(&ctx);
        assert!(projection.is_some());

        let json = serde_json::to_value(&projection.unwrap()).unwrap();
        let jobs = json["jobs"].as_array().unwrap();
        assert_eq!(jobs.len(), 2);
    }
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo nextest run -p soll-plugin gha_affected_projection`
Expected: FAIL — projection returns `None` (default impl).

- [ ] **Step 3: Implement GHA projections**

Update `crates/plugin/src/builtins/gha.rs`:

```rust
use serde::Serialize;
use soll_core::gha::{GhaJobInfo, GHA_JOB_KEY};
use crate::traits::ProjectionContext;

/// A single job entry in the GHA affected projection output.
#[derive(Debug, Serialize)]
struct GhaAffectedJob {
    workflow: String,
    job: String,
    #[serde(skip_serializing_if = "soll_core::annotations::Annotations::is_empty")]
    annotations: soll_core::annotations::Annotations,
}

/// Output of `soll affected gha`.
#[derive(Debug, Serialize)]
struct GhaAffectedData {
    jobs: Vec<GhaAffectedJob>,
}

/// A single job entry in the GHA inspect projection output.
#[derive(Debug, Serialize)]
struct GhaInspectJob {
    workflow: String,
    job: String,
    needs: Vec<String>,
    actions: Vec<String>,
    #[serde(skip_serializing_if = "soll_core::annotations::Annotations::is_empty")]
    annotations: soll_core::annotations::Annotations,
}

/// Output of `soll inspect gha`.
#[derive(Debug, Serialize)]
struct GhaInspectData {
    jobs: Vec<GhaInspectJob>,
}

impl Plugin for GhaPlugin {
    // ... existing methods unchanged ...

    fn affected_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        let affected = ctx.affected?;
        let mut jobs = Vec::new();

        for &file_id in affected.all_files() {
            if let Some(node) = ctx.graph.node(file_id) {
                if let Some(info) = node.annotations.get::<GhaJobInfo>(GHA_JOB_KEY) {
                    jobs.push(GhaAffectedJob {
                        workflow: info.workflow.clone(),
                        job: info.job_key.clone(),
                        annotations: node.annotations.clone(),
                    });
                }
            }
        }

        jobs.sort_by(|a, b| (&a.workflow, &a.job).cmp(&(&b.workflow, &b.job)));
        Some(Box::new(GhaAffectedData { jobs }))
    }

    fn inspect_projection(
        &self,
        ctx: &ProjectionContext<'_>,
    ) -> Option<Box<dyn erased_serde::Serialize>> {
        let mut jobs = Vec::new();

        for node in ctx.graph.nodes() {
            if let Some(info) = node.annotations.get::<GhaJobInfo>(GHA_JOB_KEY) {
                // Collect action imports (non-virtual-node imports from this job).
                let actions: Vec<String> = ctx.graph.imports(node.file_id)
                    .filter_map(|edge| {
                        let target_path = ctx.interner.resolve(edge.to.as_symbol_id());
                        // Actions are non-virtual paths (no '#')
                        if !target_path.contains('#') {
                            Some(target_path.to_owned())
                        } else {
                            None
                        }
                    })
                    .collect();

                jobs.push(GhaInspectJob {
                    workflow: info.workflow.clone(),
                    job: info.job_key.clone(),
                    needs: info.needs.clone(),
                    actions,
                    annotations: node.annotations.clone(),
                });
            }
        }

        jobs.sort_by(|a, b| (&a.workflow, &a.job).cmp(&(&b.workflow, &b.job)));
        Some(Box::new(GhaInspectData { jobs }))
    }
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo nextest run -p soll-plugin gha`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/plugin/
git commit -m "feat(plugin): implement GHA affected and inspect projections"
```

---

### Task 10: Remove legacy `FactCollectorRegistry::with_defaults()` and old `compose_pipeline` imports

**Files:**
- Modify: `crates/facts/src/custom/registry.rs`
- Modify: `crates/graph/src/compose.rs`
- Modify: `crates/cli/src/main.rs`

- [ ] **Step 1: Remove `with_defaults()` from `FactCollectorRegistry`**

The `PluginRegistry::build_fact_registry()` is now the canonical way to build a fact registry. Remove `with_defaults()` and update any remaining callers to use the plugin registry.

- [ ] **Step 2: Remove per-reducer imports from `compose.rs`**

The old `compose_pipeline` imported every individual reducer. The new version only imports core reducers. Remove the unused imports (jest_config, vitest_config, vitest_alias, bun_config, kotlin, php, rust, rust_test_filter, gha).

- [ ] **Step 3: Remove `build_registry_from_flag` from CLI**

Replace with plugin-based construction. The `--collectors` flag maps to plugin config overrides.

- [ ] **Step 4: Run `cargo xtask verify`**

Run: `cargo xtask verify`
Expected: PASS — full verification including fmt, clippy, and all tests.

- [ ] **Step 5: Commit**

```bash
git add crates/
git commit -m "refactor: remove legacy FactCollectorRegistry::with_defaults() and manual pipeline wiring"
```

---

### Task 11: Update `soll diagnose` for plugin-aware recommendations

**Files:**
- Modify: `crates/cli/src/main.rs` (the `run_diagnose` function)
- Modify: `crates/cli/src/diagnose.rs` (if it exists)

- [ ] **Step 1: Update diagnose to recommend plugin config**

The `diagnose` command currently recommends `soll.toml` provisions. Update it to also recommend plugin settings based on which plugin-contributed reducers resolved specifiers.

This is a lighter-touch change: the `PipelineAttribution` already tracks which reducers won. Map reducer names back to their owning plugin and recommend `[plugins.X]` entries.

- [ ] **Step 2: Run `cargo xtask verify`**

Run: `cargo xtask verify`
Expected: PASS.

- [ ] **Step 3: Commit**

```bash
git add crates/cli/
git commit -m "feat(cli): update diagnose to recommend plugin configuration"
```
