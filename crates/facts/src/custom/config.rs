//! Extractor configuration loading from `filescope.toml`.
//!
//! Merges built-in template configs (from [`super::templates`]) with any
//! user-defined extractors declared in the project's `filescope.toml`.

use filescope_core::{Language, Vfs};
use serde::Deserialize;
use std::path::{Path, PathBuf};

use super::query_runner::QueryRunner;
use super::templates::BuiltinTemplate;

/// Configuration for a single extractor (built-in or user-defined).
///
/// Built-in extractors use a sentinel `query_file` of the form
/// `<builtin:NAME>` so that [`build_runners`] can look up the query source
/// from [`BuiltinTemplate`] rather than reading from disk.
#[derive(Debug, Clone)]
pub struct ExtractorConfig {
    /// Human-readable name used in output and error messages.
    pub name: String,
    /// Path to the `.scm` query file, or a `<builtin:NAME>` sentinel.
    pub query_file: PathBuf,
    /// The source language this extractor targets.
    pub language: Language,
}

/// Raw TOML representation of a single `[[extractors]]` entry.
#[derive(Debug, Deserialize)]
struct RawExtractorEntry {
    /// Extractor name as declared in the TOML.
    name: String,
    /// Path to the query file, relative to the project root.
    query_file: String,
    /// Language string: `"typescript"`, `"tsx"`, `"javascript"`, `"jsx"`.
    language: String,
}

/// Top-level TOML document structure for `filescope.toml`.
///
/// Only the `extractors` table is read; all other fields are ignored.
#[derive(Debug, Deserialize, Default)]
struct FilescopeToml {
    /// User-defined extractor entries from `[[extractors]]` sections.
    #[serde(default)]
    extractors: Vec<RawExtractorEntry>,
}

/// Converts a template name into a sentinel `PathBuf` like `<builtin:jest-mock>`.
fn builtin_sentinel(name: &str) -> PathBuf {
    PathBuf::from(format!("<builtin:{name}>"))
}

/// Returns `true` if `path` is a built-in sentinel path.
fn is_builtin_sentinel(path: &Path) -> bool {
    path.to_string_lossy().starts_with("<builtin:")
}

/// Extracts the built-in name from a sentinel path like `<builtin:jest-mock>`.
fn sentinel_name(path: &Path) -> Option<&str> {
    let s = path.to_str()?;
    let inner = s.strip_prefix("<builtin:")?;
    inner.strip_suffix('>')
}

/// Parses a language string from TOML into a [`Language`].
///
/// Accepts common aliases case-insensitively.
fn parse_language(s: &str) -> Result<Language, String> {
    match s.to_lowercase().as_str() {
        "typescript" | "ts" => Ok(Language::TypeScript),
        "tsx" | "typescriptreact" => Ok(Language::TypeScriptReact),
        "javascript" | "js" => Ok(Language::JavaScript),
        "jsx" | "javascriptreact" => Ok(Language::JavaScriptReact),
        "rust" | "rs" => Ok(Language::Rust),
        other => Err(format!("unknown language '{other}'")),
    }
}

/// Load extractor configs from `filescope.toml`.
///
/// Returns built-in template configs followed by any user-defined extractors
/// declared in the config file. If the config file does not exist, only
/// built-in configs are returned.
///
/// # Errors
///
/// Returns `Err` if the config file exists but cannot be parsed as valid TOML
/// or if an extractor entry specifies an unknown language.
pub fn load_extractors(config_path: &Path, vfs: &dyn Vfs) -> Result<Vec<ExtractorConfig>, String> {
    let mut configs: Vec<ExtractorConfig> = BuiltinTemplate::all()
        .iter()
        .map(|t| ExtractorConfig {
            name: t.name().to_string(),
            query_file: builtin_sentinel(t.name()),
            language: t.language(),
        })
        .collect();

    let raw = match vfs.read_to_string(config_path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(configs),
        Err(e) => return Err(format!("failed to read {}: {e}", config_path.display())),
    };

    if raw.trim().is_empty() {
        return Ok(configs);
    }

    let doc: FilescopeToml = toml::from_str(&raw)
        .map_err(|e| format!("failed to parse {}: {e}", config_path.display()))?;

    for entry in doc.extractors {
        let language = parse_language(&entry.language)?;
        configs.push(ExtractorConfig {
            name: entry.name,
            query_file: PathBuf::from(entry.query_file),
            language,
        });
    }

    Ok(configs)
}

/// Build [`QueryRunner`]s from a list of [`ExtractorConfig`]s.
///
/// For built-in configs (sentinel `query_file`), the query source is fetched
/// from [`BuiltinTemplate`]. For user configs, the query source is read from
/// the VFS.
///
/// # Errors
///
/// Returns `Err` if any query file cannot be read or its source fails to
/// compile as a valid tree-sitter query.
pub fn build_runners(
    configs: &[ExtractorConfig],
    vfs: &dyn Vfs,
) -> Result<Vec<(String, QueryRunner)>, String> {
    let mut runners = Vec::with_capacity(configs.len());

    for config in configs {
        let query_source = if is_builtin_sentinel(&config.query_file) {
            let name = sentinel_name(&config.query_file).ok_or_else(|| {
                format!(
                    "malformed builtin sentinel: {}",
                    config.query_file.display()
                )
            })?;
            BuiltinTemplate::all()
                .iter()
                .find(|t| t.name() == name)
                .map(|t| t.query_source().to_string())
                .ok_or_else(|| format!("unknown built-in template '{name}'"))?
        } else {
            vfs.read_to_string(&config.query_file).map_err(|e| {
                format!(
                    "failed to read query file {}: {e}",
                    config.query_file.display()
                )
            })?
        };

        let runner = QueryRunner::new(&query_source, config.language)
            .map_err(|e| format!("extractor '{}': {e}", config.name))?;

        runners.push((config.name.clone(), runner));
    }

    Ok(runners)
}
