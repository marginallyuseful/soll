//! `BunConfigCollector` — extracts Bun test configuration from `bunfig.toml`.
//!
//! Recognises `bunfig.toml` data files via [`data_file_filter`]. The pipeline
//! reads the file, converts its TOML content to a `serde_json::Value`, and
//! passes it to [`collect`] as `AstContext::Json`. Parsed configuration is
//! stored as a `"bun_config"` annotation in the output.
//!
//! # Integration
//!
//! This collector is registered in
//! [`FactCollectorRegistry::with_defaults`](crate::custom::registry::FactCollectorRegistry::with_defaults)
//! alongside the other built-in collectors.
//!
//! [`data_file_filter`]: BunConfigCollector::data_file_filter
//! [`collect`]: BunConfigCollector::collect

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Typed annotation key for Bun test configuration extracted from `bunfig.toml`.
pub const BUN_CONFIG: AnnotationKey<BunTestConfig> =
    AnnotationKey::new("bun_config", TypeTag::BunConfig);

/// Bun test runner configuration extracted from a `bunfig.toml` file.
///
/// Mirrors the `[test]` section of
/// [bunfig.toml](https://bun.sh/docs/runtime/bunfig#test). Only the fields
/// relevant to static test file selection are captured — runtime-only options
/// (timeout, bail, etc.) are intentionally omitted because the soll graph does
/// not need them.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BunTestConfig {
    /// Paths to modules that are loaded before every test file.
    ///
    /// Corresponds to `test.preload` in `bunfig.toml`. Each entry is a
    /// relative path or bare specifier that creates an implicit dependency
    /// edge from every test file to the preload module.
    pub preload: Vec<String>,

    /// Root directory for test file discovery.
    ///
    /// Corresponds to `test.root` in `bunfig.toml`. When present, limits
    /// test file matching to this directory subtree.
    pub root: Option<String>,

    /// Glob patterns for paths to exclude from test discovery.
    ///
    /// Corresponds to `test.pathIgnorePatterns` in `bunfig.toml`. Files
    /// matching any pattern are excluded even if they otherwise look like
    /// test files.
    pub path_ignore_patterns: Vec<String>,
}

impl soll_core::annotations::OrderedPayload for BunTestConfig {}

/// Extracts Bun test configuration from `bunfig.toml` files.
///
/// Operates on JSON data files only — the pipeline converts the TOML content
/// to a `serde_json::Value` before calling [`collect`]. The collector inspects
/// the `"test"` key of the top-level object and populates a [`BunTestConfig`]
/// with the `preload`, `root`, and `pathIgnorePatterns` fields.
///
/// The resulting config is stored in `CollectorOutput.annotations` under the
/// key `"bun_config"`.
///
/// [`collect`]: BunConfigCollector::collect
#[derive(Debug)]
pub struct BunConfigCollector {
    /// Glob filter for `bunfig.toml` data files.
    ///
    /// Matches `**/bunfig.toml`. The pipeline uses this to trigger the TOML
    /// read + parse path in `extract_data_file`.
    data_file_filter: FileFilter,
}

impl BunConfigCollector {
    /// Creates a new `BunConfigCollector` with its default glob pattern.
    pub fn new() -> Self {
        Self {
            data_file_filter: FileFilter::Glob(vec!["**/bunfig.toml".to_owned()]),
        }
    }
}

impl Default for BunConfigCollector {
    /// Returns a new `BunConfigCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for BunConfigCollector {
    /// Human-readable name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "BunConfig"
    }

    /// Languages this collector applies to when processing source files.
    ///
    /// Returns an empty slice because `bunfig.toml` is a data file, not a
    /// source file in any supported language. The collector is triggered
    /// solely through [`data_file_filter`](Self::data_file_filter).
    fn languages(&self) -> &[Language] {
        &[]
    }

    /// No AST is needed — the collector works from the pre-parsed JSON value.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    fn writes_cross_file_annotations(&self) -> &[&'static str] {
        &[BUN_CONFIG.name]
    }

    /// No source file filter — this collector only handles data files.
    fn file_filter(&self) -> Option<&FileFilter> {
        None
    }

    /// Opts this collector into TOML data file processing for `bunfig.toml`.
    ///
    /// When a file matches this filter, the pipeline reads it, converts the
    /// TOML to a `serde_json::Value`, and calls [`collect`] with
    /// `AstContext::Json`.
    ///
    /// [`collect`]: BunConfigCollector::collect
    fn data_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.data_file_filter)
    }

    /// Extract Bun test configuration from the JSON-converted TOML value.
    ///
    /// Dispatches on the AST context variant:
    ///
    /// - `AstContext::Json { value }` — extracts the `"test"` key from the
    ///   top-level object and populates a [`BunTestConfig`] with `preload`,
    ///   `root`, and `pathIgnorePatterns`.
    /// - Any other variant — returns `CollectorOutput::default()` without error.
    ///
    /// The resulting config is always stored under `"bun_config"` in
    /// `CollectorOutput.annotations`, even when the `[test]` section is
    /// absent (in which case `BunTestConfig::default()` is used). This
    /// ensures downstream consumers can distinguish "bunfig.toml exists but
    /// has no test config" from "no bunfig.toml at all".
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let value = match &ctx.ast {
            AstContext::Json { value } => value,
            _ => return CollectorOutput::default(),
        };

        let config = extract_bun_test_config(value);

        let mut output = CollectorOutput::default();
        output.annotations.set(&BUN_CONFIG, &config);
        output
    }
}

/// Extracts a [`BunTestConfig`] from a JSON-converted bunfig.toml value.
///
/// Looks for a `"test"` key in the top-level object and reads the three
/// relevant sub-keys. Missing keys produce default values (empty vec, None).
/// Non-object or non-existent `"test"` sections produce a default config.
fn extract_bun_test_config(value: &serde_json::Value) -> BunTestConfig {
    let test_section = match value.get("test") {
        Some(section) if section.is_object() => section,
        _ => return BunTestConfig::default(),
    };

    let preload = test_section
        .get("preload")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(|s| s.to_owned()))
                .collect()
        })
        .unwrap_or_default();

    let root = test_section
        .get("root")
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned());

    let path_ignore_patterns = test_section
        .get("pathIgnorePatterns")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(|s| s.to_owned()))
                .collect()
        })
        .unwrap_or_default();

    BunTestConfig {
        preload,
        root,
        path_ignore_patterns,
    }
}
