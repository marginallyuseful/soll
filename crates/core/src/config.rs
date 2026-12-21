//! Configuration types for the soll pipeline.
//!
//! [`SollConfig`] represents the contents of a `soll.toml` file.
//! It controls which reducers and collectors are active in the pipeline.
//! Sub-section structs use serde with kebab-case field names and
//! `deny_unknown_fields` so that typos in config files produce hard errors
//! instead of silent misconfig. The top-level `SollConfig` omits
//! `deny_unknown_fields` because `PluginConfig` uses `#[serde(flatten)]`
//! with arbitrary plugin-name keys.

use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::xxh3_64;

use crate::plugin_config::PluginConfig;
use crate::vfs::Vfs;

/// Returns `true` — used as a serde default for boolean fields that default to enabled.
fn default_true() -> bool {
    true
}

/// Message that names `resolve.tsconfig-paths` as a key without effect.
pub const TSCONFIG_PATHS_NO_EFFECT_WARNING: &str = "warning: resolve.tsconfig-paths has no effect. soll resolves the imports of script files as TypeScript does in every configuration. Remove the key from soll.toml and the --provision tsconfig-paths flag.";

/// A problem in a configuration that does not stop the run.
///
/// The functions of this crate return warnings as values. The caller decides
/// where to show them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigWarning {
    /// The configuration sets `resolve.tsconfig-paths`, which has no effect.
    TsconfigPathsHasNoEffect,
}

impl fmt::Display for ConfigWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TsconfigPathsHasNoEffect => f.write_str(TSCONFIG_PATHS_NO_EFFECT_WARNING),
        }
    }
}

fn strip_tsconfig_paths(table: &mut toml::Table) -> bool {
    table
        .get_mut("resolve")
        .and_then(toml::Value::as_table_mut)
        .and_then(|resolve| resolve.remove("tsconfig-paths"))
        .is_some()
}

/// Top-level configuration for the soll pipeline.
///
/// Represents the full `soll.toml` file. All sections are optional and
/// default to sensible values, so an empty TOML file is valid. Unknown keys
/// in sub-sections (`[resolve]`, `[analysis]`, `[cache]`) produce a hard
/// deserialization error. The top-level struct does not use `deny_unknown_fields`
/// because the `[plugins]` section uses `#[serde(flatten)]` with arbitrary
/// plugin-name keys, which is incompatible with serde's `deny_unknown_fields`.
///
/// Use [`content_hash`](Self::content_hash) to produce a stable 64-bit digest
/// for cache invalidation: when the config changes, the hash changes, and
/// all cached graph data is invalidated.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct SollConfig {
    /// Import resolution settings.
    #[serde(default)]
    pub resolve: ResolveConfig,
    /// Static analysis settings.
    #[serde(default)]
    pub analysis: AnalysisConfig,
    /// Cache behavior settings.
    #[serde(default)]
    pub cache: CacheConfig,
    /// Plugin configuration.
    #[serde(default)]
    pub plugins: PluginConfig,
    /// Settings for the `affected` sub-command's changed-file resolution.
    #[serde(default)]
    pub affected: AffectedConfig,
}

/// Known provision names that map to config fields.
///
/// Used by the CLI to validate `--provision` arguments and to produce
/// helpful error messages listing valid options.
pub const KNOWN_PROVISIONS: &[&str] = &[
    "file-relative",
    "tsconfig-paths",
    "workspaces",
    "package-manager",
    "package-imports",
    "barrels",
    "rust-test-filters",
    "bundler",
    "browser-test",
];

/// Known collector names that map to fact collectors.
///
/// Used by the CLI to validate `--collector` arguments and to produce
/// helpful error messages listing valid options.
pub const KNOWN_COLLECTORS: &[&str] = &["jest-mock", "dynamic-require", "react-lazy"];

impl SollConfig {
    /// Returns a config with all provisions and collectors disabled (pure core).
    ///
    /// The resulting pipeline uses the `ExactMatchReducer`, the TypeScript
    /// replay and no fact collectors.
    pub fn core_only() -> Self {
        Self {
            resolve: ResolveConfig {
                file_relative: false,
                workspaces: false,
                package_manager: false,
                package_imports: false,
            },
            analysis: AnalysisConfig {
                barrels: false,
                rust_test_filters: false,
                bundler: false,
                browser_test: false,
            },
            cache: CacheConfig::default(),
            plugins: PluginConfig::default(),
            affected: AffectedConfig::default(),
        }
    }

    /// Returns a config with all provisions enabled.
    ///
    /// Used by `soll diagnose` to run the full pipeline and observe
    /// which reducers actually resolve specifiers.
    pub fn all_provisions() -> Self {
        Self {
            resolve: ResolveConfig {
                file_relative: true,
                workspaces: true,
                package_manager: true,
                package_imports: true,
            },
            analysis: AnalysisConfig {
                barrels: true,
                rust_test_filters: true,
                bundler: true,
                browser_test: true,
            },
            cache: CacheConfig::default(),
            plugins: PluginConfig::default(),
            affected: AffectedConfig::default(),
        }
    }

    /// Enables a single provision by name, returning `Err` for unknown names.
    ///
    /// Provision names use kebab-case (e.g. `"file-relative"`, `"tsconfig-paths"`).
    /// Returns `Err(String)` listing valid provision names when the name is unknown.
    /// Returns the warnings that the provision causes: `"tsconfig-paths"` has no effect.
    pub fn enable_provision(&mut self, name: &str) -> Result<Vec<ConfigWarning>, String> {
        let mut warnings = Vec::new();
        match name {
            "file-relative" => self.resolve.file_relative = true,
            "tsconfig-paths" => warnings.push(ConfigWarning::TsconfigPathsHasNoEffect),
            "workspaces" => self.resolve.workspaces = true,
            "package-manager" => self.resolve.package_manager = true,
            "package-imports" => self.resolve.package_imports = true,
            "barrels" => self.analysis.barrels = true,
            "rust-test-filters" => self.analysis.rust_test_filters = true,
            "bundler" => self.analysis.bundler = true,
            "browser-test" => self.analysis.browser_test = true,
            _ => {
                return Err(format!(
                    "unknown provision '{}'. Valid provisions: {}",
                    name,
                    KNOWN_PROVISIONS.join(", ")
                ))
            }
        }
        Ok(warnings)
    }

    /// Computes an xxHash3-64 digest of the canonical TOML serialization.
    ///
    /// Two configs with identical field values produce identical hashes, regardless
    /// of the order fields appeared in the original TOML source. This is because
    /// the hash is computed from the *serialized* form, which has deterministic
    /// field ordering from serde.
    ///
    /// Used by the graph crate to detect config changes for cache invalidation.
    pub fn content_hash(&self) -> u64 {
        let canonical = toml::to_string(self).expect("SollConfig always serializes to TOML");
        xxh3_64(canonical.as_bytes())
    }

    /// Parses a `SollConfig` from a TOML string.
    ///
    /// Returns `Err(String)` when the TOML is syntactically invalid or contains
    /// unknown keys in sub-sections (enforced by `deny_unknown_fields` on
    /// `ResolveConfig`, `AnalysisConfig`, and `CacheConfig`).
    ///
    /// The deprecated key `resolve.tsconfig-paths` is accepted with any value
    /// and dropped before the deserialization.
    pub fn from_toml(s: &str) -> Result<Self, String> {
        Self::parse_toml(s).map(|(config, _)| config)
    }

    fn parse_toml(s: &str) -> Result<(Self, bool), String> {
        let mut table: toml::Table = s.parse().map_err(|e: toml::de::Error| e.to_string())?;
        if !strip_tsconfig_paths(&mut table) {
            let config = toml::from_str(s).map_err(|e: toml::de::Error| e.to_string())?;
            return Ok((config, false));
        }
        let config = table.try_into().map_err(|e| e.to_string())?;
        Ok((config, true))
    }

    /// Loads config from `soll.toml` in `root`, or returns [`Default`] if missing.
    ///
    /// Reads `{root}/soll.toml` through the provided [`Vfs`]. If the file does
    /// not exist, returns `SollConfig::default()`. If the file exists but
    /// contains invalid TOML or unknown keys, returns `Err(String)`: a broken
    /// config file is a hard error that the caller must report. The message
    /// names the file and keeps the TOML parser message, with its line and
    /// column.
    ///
    /// Returns the warnings of the load together with the config. The function
    /// prints nothing.
    pub fn load_or_default(
        root: &Path,
        vfs: &dyn Vfs,
    ) -> Result<(Self, Vec<ConfigWarning>), String> {
        let config_path = root.join("soll.toml");
        match vfs.read_to_string(&config_path) {
            Ok(contents) => {
                let (config, had_deprecated_key) = Self::parse_toml(&contents).map_err(|e| {
                    format!(
                        "failed to parse soll.toml at {}: {e}",
                        config_path.display()
                    )
                })?;
                let warnings = if had_deprecated_key {
                    vec![ConfigWarning::TsconfigPathsHasNoEffect]
                } else {
                    Vec::new()
                };
                Ok((config, warnings))
            }
            Err(_) => Ok((Self::default(), Vec::new())),
        }
    }
}

/// Configuration for import specifier resolution.
///
/// Controls which resolution strategies are active in the reducer pipeline.
/// Each field maps to a specific [`SpecifierReducer`] in the pipeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ResolveConfig {
    /// When `true`, enables extension probing for relative imports (e.g. `./foo` → `./foo.ts`).
    ///
    /// Maps to [`ExtensionProbeReducer`] in the pipeline.
    /// Default: `true`.
    #[serde(default = "default_true")]
    pub file_relative: bool,

    /// When `true`, enables workspace package specifier resolution.
    ///
    /// Maps to [`WorkspaceReducer`] in the pipeline.
    /// Default: `true`.
    #[serde(default = "default_true")]
    pub workspaces: bool,

    /// When `true`, enables lockfile-based package specifier resolution.
    ///
    /// Maps to [`PackageManagerReducer`] in the pipeline. When enabled, bare
    /// specifiers like `"lodash"` are validated against the project lockfile
    /// (npm, pnpm, yarn, bun) and resolved as `External` if found.
    /// Default: `false`.
    #[serde(default)]
    pub package_manager: bool,

    /// When `true`, enables resolution of `#`-prefixed subpath imports
    /// through the nearest `package.json` `imports` field.
    ///
    /// Maps to [`PackageImportsReducer`] in the pipeline.
    /// Default: `true`.
    #[serde(default = "default_true")]
    pub package_imports: bool,
}

impl Default for ResolveConfig {
    fn default() -> Self {
        Self {
            file_relative: true,
            workspaces: true,
            package_manager: false,
            package_imports: true,
        }
    }
}

/// Configuration for static analysis features.
///
/// Controls which enrichment reducers are active in the pipeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct AnalysisConfig {
    /// When `true`, enables barrel file detection and `StarExportInBarrel` diagnostics.
    ///
    /// Maps to [`BarrelClassifierReducer`] in the pipeline.
    /// Default: `true`.
    #[serde(default = "default_true")]
    pub barrels: bool,

    /// When `true`, enables nextest filter expression enrichment for Rust test files.
    ///
    /// Maps to [`RustTestFilterEnricher`] in the pipeline. Annotates graph nodes
    /// with `rust.nextest_filter` containing a per-file nextest filter expression
    /// derived from the file's module path and owning crate.
    /// Default: `false`.
    #[serde(default)]
    pub rust_test_filters: bool,

    /// When `true`, enables chunk node restoration from the bundler plugin store.
    ///
    /// Maps to [`BundlerReducer`] in the pipeline. Chunk nodes and chunk-to-source
    /// edges from a previous bundler build are loaded into the graph.
    /// Default: `false`.
    #[serde(default)]
    pub bundler: bool,

    /// When `true`, enables test-to-chunk edge restoration from the browser-test plugin store.
    ///
    /// Maps to [`BrowserTestReducer`] in the pipeline. Test-to-chunk edges from
    /// previous test runs are loaded into the graph, enabling affected-set
    /// traversal through the source-to-chunk-to-test chain.
    /// Default: `false`.
    #[serde(default, rename = "browser-test")]
    pub browser_test: bool,
}

impl Default for AnalysisConfig {
    fn default() -> Self {
        Self {
            barrels: true,
            rust_test_filters: false,
            bundler: false,
            browser_test: false,
        }
    }
}

/// Configuration for the `affected` sub-command's changed-file resolution.
///
/// Distinct from [`ResolveConfig`] / [`AnalysisConfig`], which govern the
/// graph-building pipeline: these settings instead govern how `soll affected`
/// turns a `--changed`/`--base` invocation into the seed set (changed files +
/// changed packages) fed into `AffectedSet::compute_with_deps`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct AffectedConfig {
    /// When `true`, dependency-manifest changes among `--changed` paths
    /// (JS lockfiles, `package.json`, `Cargo.lock`) are auto-detected and
    /// either precisely diffed against their base pre-image or
    /// conservatively deopted to their package/workspace scope (F-1).
    ///
    /// This is the sole enable/disable mechanism for manifest-change
    /// handling — there is no per-invocation CLI flag. Set to `false` to
    /// fully opt out (a manifest-only change then behaves as an ordinary,
    /// un-importable changed file, with no synthesized package diff or
    /// deopt — this reintroduces the F-1 failure mode by design, for repos
    /// that need the escape hatch).
    ///
    /// Default: `true`.
    #[serde(default = "default_true")]
    pub manifest_deopt: bool,
}

impl Default for AffectedConfig {
    fn default() -> Self {
        Self {
            manifest_deopt: true,
        }
    }
}

/// Configuration for graph cache behavior.
///
/// Controls how the graph cache is invalidated. By default the cache includes
/// a hash of the soll binary's source code so that upgrading soll (or adding
/// new language support) automatically rebuilds the graph. Repos that ARE soll
/// (where every commit changes the source) should set `source-versioned = false`
/// to avoid permanent cache misses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct CacheConfig {
    /// When `true`, the graph cache invalidation key includes a hash of soll's
    /// own source code and dependency versions. This ensures that upgrading soll
    /// (e.g., adding GHA language support) triggers a full graph rebuild.
    ///
    /// Set to `false` for repos that ARE the soll codebase, where every commit
    /// changes the source hash and would cause permanent cache misses.
    ///
    /// Default: `true`.
    #[serde(default = "default_true")]
    pub source_versioned: bool,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            source_versioned: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sets_tsconfig_paths(toml_text: &str) -> Option<bool> {
        SollConfig::parse_toml(toml_text)
            .ok()
            .map(|(_, had_deprecated_key)| had_deprecated_key)
    }

    #[test]
    fn parse_toml_detects_the_key_with_any_value() {
        for value in ["true", "false", "\"yes\"", "{ a = 1 }"] {
            let toml_text = format!("[resolve]\ntsconfig-paths = {value}\n");

            assert_eq!(sets_tsconfig_paths(&toml_text), Some(true), "{value}");
        }
    }

    #[test]
    fn parse_toml_ignores_other_keys_and_rejects_invalid_text() {
        assert_eq!(
            sets_tsconfig_paths("[resolve]\nworkspaces = true\n"),
            Some(false)
        );
        assert_eq!(sets_tsconfig_paths(""), Some(false));
        assert_eq!(
            sets_tsconfig_paths("[analysis]\ntsconfig-paths = true\n"),
            None
        );
        assert_eq!(sets_tsconfig_paths("not toml ["), None);
    }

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

    #[test]
    fn affected_manifest_deopt_defaults_to_true() {
        let config = SollConfig::default();
        assert!(config.affected.manifest_deopt);
    }

    #[test]
    fn affected_section_can_disable_manifest_deopt() {
        let toml_str = r#"
[affected]
manifest-deopt = false
"#;
        let config = SollConfig::from_toml(toml_str).unwrap();
        assert!(!config.affected.manifest_deopt);
    }
}
