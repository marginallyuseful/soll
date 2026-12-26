//! Configuration types for the plugin system.
//!
//! These live in soll-core so that [`SollConfig`] can own a [`PluginConfig`]
//! without creating a circular dependency with the plugin crate.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Top-level plugin configuration from `soll.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginConfig {
    /// Per-plugin settings keyed by plugin name.
    #[serde(flatten)]
    pub plugins: BTreeMap<String, PluginEntry>,
}

/// Configuration for a single plugin.
///
/// Supports three shapes in TOML:
///
/// - `plugin = true` / `plugin = false` — simple enable/disable.
/// - `[plugins.name]\nfeature = true` — enable with feature toggles.
/// - `[plugins.name]\nsources = [...]` — arbitrary plugin-specific config
///   (e.g. the generated-freshness plugin). The raw TOML value is preserved
///   so each plugin can deserialize it with its own types.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PluginEntry {
    /// Simple enable/disable.
    Enabled(bool),
    /// Enable with feature overrides.
    Features(BTreeMap<String, bool>),
    /// Arbitrary plugin config (opaque TOML table).
    ///
    /// Catches any table that does not fit the `Features` shape (e.g. tables
    /// containing arrays or nested objects). The plugin itself is responsible
    /// for deserializing the inner value via its own config types.
    Opaque(toml::Value),
}

impl PluginEntry {
    /// Returns `true` if this entry enables the plugin.
    ///
    /// `Enabled(false)` is the only variant that disables a plugin.
    /// Both `Features` and `Opaque` imply that the user supplied config,
    /// so the plugin is considered enabled.
    pub fn is_enabled(&self) -> bool {
        match self {
            PluginEntry::Enabled(v) => *v,
            PluginEntry::Features(_) | PluginEntry::Opaque(_) => true,
        }
    }

    /// Returns `true` when the entry disables the plugin or sets its feature `enabled` to `false`.
    pub fn is_switched_off(&self) -> bool {
        !self.is_enabled()
            || self
                .feature_overrides()
                .is_some_and(|features| features.get("enabled") == Some(&false))
    }

    /// Returns the feature overrides, if any.
    pub fn feature_overrides(&self) -> Option<&BTreeMap<String, bool>> {
        match self {
            PluginEntry::Enabled(_) | PluginEntry::Opaque(_) => None,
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
        let mut features = BTreeMap::new();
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
