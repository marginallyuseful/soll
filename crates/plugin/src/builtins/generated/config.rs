//! Configuration types for the `[plugins.generated]` section of soll.toml.
//!
//! Defines which dist files are considered "generated" and which source
//! entrypoints they are built from. The plugin uses this mapping to check
//! whether a dist file is stale relative to its sources.

use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::xxh3_64;

/// Top-level config for the generated-file freshness plugin.
///
/// Loaded from the `[plugins.generated]` table in soll.toml. If the table is
/// absent, `sources` defaults to an empty list, which makes the plugin a
/// no-op for that project.
///
/// ## Example (soll.toml)
///
/// ```toml
/// [plugins.generated]
/// sources = [
///   { dist = ".github/actions/build-cli/dist/index.js", entrypoints = [".github/actions/build-cli/src/index.ts"] },
/// ]
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct GeneratedConfig {
    /// Mapping of dist files to their source entrypoints.
    ///
    /// Each entry declares one dist file and all the TS/JS entrypoints that
    /// a bundler uses to produce it. Empty by default so projects that do not
    /// have generated files require no explicit opt-out.
    #[serde(default)]
    pub sources: Vec<GeneratedSource>,
}

impl GeneratedConfig {
    /// Produces a stable 64-bit hash of the config for cache invalidation.
    ///
    /// The hash is derived from a canonical TOML serialisation of `self`, so
    /// two configs with identical contents always return the same value, and
    /// any change to the sources list produces a different hash. Uses xxh3_64
    /// for speed on hot paths.
    pub fn content_hash(&self) -> u64 {
        let canonical = toml::to_string(self).unwrap_or_default();
        xxh3_64(canonical.as_bytes())
    }

    /// Returns the `GeneratedSource` whose `dist` field matches `dist`, if any.
    ///
    /// Used by the freshness checker to locate the entrypoints for a given
    /// dist file without cloning the entire sources list.
    pub fn source_for_dist(&self, dist: &str) -> Option<&GeneratedSource> {
        self.sources.iter().find(|s| s.dist == dist)
    }
}

/// A single dist-to-entrypoints mapping for a generated file.
///
/// `dist` is the path (relative to the repository root) to the bundled output
/// file. `entrypoints` are the source files that a bundler reads to produce it.
/// When any entrypoint (or a file it transitively imports) changes, the dist
/// file must be rebuilt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct GeneratedSource {
    /// Repository-relative path to the generated dist file.
    pub dist: String,

    /// Source entrypoints that the bundler uses to produce `dist`.
    ///
    /// Defaults to an empty list so a source entry with only a `dist` key is
    /// valid TOML (the plugin will simply have no entrypoints to track).
    #[serde(default)]
    pub entrypoints: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_config_deserialize_sources() {
        let toml_str = r#"
sources = [
  { dist = ".github/actions/build-cli/dist/index.js", entrypoints = [".github/actions/build-cli/src/index.ts"] },
]
"#;
        let config: GeneratedConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(config.sources.len(), 1);
        assert_eq!(
            config.sources[0].dist,
            ".github/actions/build-cli/dist/index.js"
        );
        assert_eq!(
            config.sources[0].entrypoints,
            vec![".github/actions/build-cli/src/index.ts"]
        );
    }

    #[test]
    fn generated_config_multiple_entrypoints() {
        let toml_str = r#"
sources = [
  { dist = "dist/bundle.js", entrypoints = ["src/a.ts", "src/b.ts"] },
]
"#;
        let config: GeneratedConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(config.sources[0].entrypoints.len(), 2);
    }

    #[test]
    fn generated_config_empty_sources() {
        let toml_str = r#"sources = []"#;
        let config: GeneratedConfig = toml::from_str(toml_str).unwrap();
        assert!(config.sources.is_empty());
    }

    #[test]
    fn generated_config_optional_entrypoints() {
        let toml_str = r#"
sources = [
  { dist = "dist/bundle.js" },
]
"#;
        let config: GeneratedConfig = toml::from_str(toml_str).unwrap();
        assert!(config.sources[0].entrypoints.is_empty());
    }

    #[test]
    fn generated_config_content_hash_deterministic() {
        let toml_str = r#"
sources = [
  { dist = "a.js", entrypoints = ["a.ts"] },
]
"#;
        let c1: GeneratedConfig = toml::from_str(toml_str).unwrap();
        let c2: GeneratedConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(c1.content_hash(), c2.content_hash());
    }
}
