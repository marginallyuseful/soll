//! Configuration types for the `[plugins.generated]` section of soll.toml.
//!
//! Defines which files are considered "generated" via glob patterns. The plugin
//! uses this to identify dist files whose freshness should be tracked. Source
//! entrypoints are specified via `@soll-source` lines in the file header itself,
//! not in the config.

use serde::{Deserialize, Serialize};
use soll_core::path::RootRelativePath;
use soll_facts::custom::traits::FileFilter;
use xxhash_rust::xxh3::xxh3_64;

/// Top-level config for the generated-file freshness plugin.
///
/// Loaded from the `[plugins.generated]` table in soll.toml. If the table is
/// absent, `files` defaults to an empty list, which makes the plugin a
/// no-op for that project.
///
/// ## Example (soll.toml)
///
/// ```toml
/// [plugins.generated]
/// files = [".github/actions/*/dist/*.js"]
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct GeneratedConfig {
    /// Glob patterns identifying generated dist files.
    ///
    /// Each pattern is matched against root-relative file paths. Files matching
    /// any pattern are treated as generated dist files whose freshness is
    /// tracked. Source entrypoints are read from `@soll-source` lines in the
    /// file header, not from this config. Empty by default so projects without
    /// generated files require no explicit opt-out.
    #[serde(default)]
    pub files: Vec<String>,
}

impl GeneratedConfig {
    /// Parses the `[plugins.generated]` table.
    ///
    /// Returns the error text of the first key that has the wrong type.
    pub fn from_toml(section: &toml::Value) -> Result<Self, String> {
        section
            .clone()
            .try_into()
            .map_err(|error| error.to_string())
    }

    /// Produces a stable 64-bit hash of the config for cache invalidation.
    ///
    /// The hash is derived from a canonical TOML serialisation of `self`, so
    /// two configs with identical contents always return the same value, and
    /// any change to the files list produces a different hash. Uses xxh3_64
    /// for speed on hot paths.
    pub fn content_hash(&self) -> u64 {
        let canonical = toml::to_string(self).unwrap_or_default();
        xxh3_64(canonical.as_bytes())
    }

    /// Returns `true` if `path` matches any pattern in [`files`](Self::files).
    ///
    /// Uses the same glob matching semantics as [`FileFilter::Glob`]. Returns
    /// `false` when `files` is empty or no pattern matches.
    pub fn matches(&self, path: &str) -> bool {
        if self.files.is_empty() {
            return false;
        }
        let filter = FileFilter::Glob(self.files.clone());
        filter.matches(&RootRelativePath::new(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_config_deserialize_files() {
        let toml_str = r#"
files = [".github/actions/*/dist/*.js"]
"#;
        let config: GeneratedConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(config.files.len(), 1);
        assert_eq!(config.files[0], ".github/actions/*/dist/*.js");
    }

    #[test]
    fn generated_config_multiple_patterns() {
        let toml_str = r#"
files = ["dist/*.js", "build/*.js"]
"#;
        let config: GeneratedConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(config.files.len(), 2);
    }

    #[test]
    fn generated_config_empty_files() {
        let toml_str = r#"files = []"#;
        let config: GeneratedConfig = toml::from_str(toml_str).unwrap();
        assert!(config.files.is_empty());
    }

    #[test]
    fn generated_config_content_hash_deterministic() {
        let toml_str = r#"
files = ["dist/*.js"]
"#;
        let c1: GeneratedConfig = toml::from_str(toml_str).unwrap();
        let c2: GeneratedConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(c1.content_hash(), c2.content_hash());
    }

    #[test]
    fn generated_config_matches_glob() {
        let config = GeneratedConfig {
            files: vec![".github/actions/*/dist/*.js".to_string()],
        };
        assert!(config.matches(".github/actions/build-cli/dist/index.js"));
        assert!(!config.matches("src/index.ts"));
    }

    #[test]
    fn generated_config_matches_exact() {
        let config = GeneratedConfig {
            files: vec!["dist/index.js".to_string()],
        };
        assert!(config.matches("dist/index.js"));
        assert!(!config.matches("dist/other.js"));
    }

    #[test]
    fn generated_config_matches_empty_returns_false() {
        let config = GeneratedConfig { files: vec![] };
        assert!(!config.matches("dist/index.js"));
    }
}
