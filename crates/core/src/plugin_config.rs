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
