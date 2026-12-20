//! `TsconfigDepCollector` — marks `tsconfig.json` data files and records their
//! `extends` target.
//!
//! Recognises `tsconfig.json` and `tsconfig.*.json` files via
//! [`data_file_filter`]. The pipeline reads each file, parses it as a
//! `serde_json::Value`, and passes it to [`collect`] as `AstContext::Json`.
//!
//! Two annotations are written per matching file:
//!
//! - [`TSCONFIG_DEP_KEY`] — always set to [`TSCONFIG_DEP_VALUE`] (`"tsconfig_dep"`).
//!   Acts as a membership marker so downstream reducers can identify tsconfig
//!   data nodes in the graph without inspecting every file.
//! - [`TSCONFIG_EXTENDS_KEY`] — set to the raw `extends` string from the JSON
//!   when present. The reducer (OOB-004) resolves this relative path to an
//!   absolute tsconfig path and creates the directed edge.
//!
//! If `extends` is an array (TypeScript 5.0 multi-extends), only the first
//! element is stored. Full multi-extends support is deferred.
//!
//! # Integration
//!
//! This collector is registered in
//! [`FactCollectorRegistry::with_defaults`](crate::custom::registry::FactCollectorRegistry::with_defaults)
//! alongside the other built-in collectors.
//!
//! [`data_file_filter`]: TsconfigDepCollector::data_file_filter
//! [`collect`]: TsconfigDepCollector::collect

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Typed annotation key written on every `tsconfig*.json` file to mark it as a
/// tsconfig dependency node.
///
/// The value is always [`TSCONFIG_DEP_VALUE`] — a fixed string marker that
/// signals "this file is a tsconfig.json". Downstream reducers test for
/// presence of this annotation to identify tsconfig data nodes.
pub const TSCONFIG_DEP_KEY: AnnotationKey<String> =
    AnnotationKey::new("tsconfig_dep", TypeTag::String);

/// Marker value stored under [`TSCONFIG_DEP_KEY`] on every `tsconfig*.json`
/// file.
pub const TSCONFIG_DEP_VALUE: &str = "tsconfig_dep";

/// Typed annotation key storing the raw `extends` path from a `tsconfig.json`.
///
/// When a tsconfig has an `extends` field, its raw string value is stored
/// here exactly as it appears in the JSON — no path resolution is applied.
/// The `TsconfigDepReducer` (OOB-004) resolves it relative to the tsconfig
/// directory when building the graph edge.
///
/// Absent when the tsconfig has no `extends` field.
pub const TSCONFIG_EXTENDS_KEY: AnnotationKey<String> =
    AnnotationKey::new("tsconfig_extends", TypeTag::String);

/// Marks `tsconfig.json` / `tsconfig.*.json` data files with dependency
/// tracking annotations.
///
/// Detection is purely filename-based via [`data_file_filter`]. For each
/// matching file the collector:
///
/// 1. Sets [`TSCONFIG_DEP_KEY`] to [`TSCONFIG_DEP_VALUE`] unconditionally.
/// 2. If the JSON has a top-level `"extends"` string (or array), sets
///    [`TSCONFIG_EXTENDS_KEY`] to the raw extends path.
///
/// No AST parsing beyond the JSON parse is required.
///
/// [`data_file_filter`]: TsconfigDepCollector::data_file_filter
#[derive(Debug)]
pub struct TsconfigDepCollector {
    /// Glob filter for `tsconfig*.json` data files.
    ///
    /// Matches `**/tsconfig.json` and `**/tsconfig.*.json`. The pipeline
    /// uses this to trigger the JSON read + parse path in `extract_data_file`.
    data_file_filter: FileFilter,
}

impl TsconfigDepCollector {
    /// Creates a new `TsconfigDepCollector` with its default glob patterns.
    ///
    /// Matches `**/tsconfig.json` and `**/tsconfig.*.json` at any depth in
    /// the project, covering the common variants (`tsconfig.base.json`,
    /// `tsconfig.build.json`, etc.).
    pub fn new() -> Self {
        Self {
            data_file_filter: FileFilter::Glob(vec![
                "**/tsconfig.json".to_owned(),
                "**/tsconfig.*.json".to_owned(),
            ]),
        }
    }
}

impl Default for TsconfigDepCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for TsconfigDepCollector {
    /// Human-readable name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "TsconfigDep"
    }

    /// Languages this collector applies to when processing source files.
    ///
    /// Returns an empty slice because tsconfig files are JSON data files, not
    /// source files in any supported language. The collector is triggered solely
    /// through [`data_file_filter`](Self::data_file_filter).
    fn languages(&self) -> &[Language] {
        &[]
    }

    /// No AST is needed — the collector works from the pre-parsed JSON value.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    fn writes_cross_file_annotations(&self) -> &[&'static str] {
        &[TSCONFIG_DEP_KEY.name, TSCONFIG_EXTENDS_KEY.name]
    }

    /// No source file filter — this collector only handles data files.
    fn file_filter(&self) -> Option<&FileFilter> {
        None
    }

    /// Opts this collector into JSON data file processing for `tsconfig*.json`.
    ///
    /// When a file matches this filter, the pipeline reads it, parses the JSON,
    /// and calls [`collect`] with `AstContext::Json`.
    ///
    /// [`collect`]: TsconfigDepCollector::collect
    fn data_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.data_file_filter)
    }

    /// Extract tsconfig dependency annotations from the JSON value.
    ///
    /// Dispatches on the AST context variant:
    ///
    /// - `AstContext::Json { value }` — writes [`TSCONFIG_DEP_KEY`] and,
    ///   when `extends` is present, [`TSCONFIG_EXTENDS_KEY`].
    /// - Any other variant — returns `CollectorOutput::default()` without error.
    ///
    /// For `extends`:
    /// - String value → stored as-is.
    /// - Array (TypeScript 5.0 multi-extends) → first element stored; remaining
    ///   elements are ignored (full support deferred to a future task).
    /// - Missing or non-string/array → [`TSCONFIG_EXTENDS_KEY`] is not set.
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

        let mut output = CollectorOutput::default();

        // Always mark this file as a tsconfig dependency node.
        output
            .annotations
            .set(&TSCONFIG_DEP_KEY, &TSCONFIG_DEP_VALUE.to_owned());

        // Extract the raw extends path if present.
        if let Some(extends_str) = extract_extends(value) {
            output
                .annotations
                .set(&TSCONFIG_EXTENDS_KEY, &extends_str.to_owned());
        }

        output
    }
}

/// Extracts the raw `extends` string from a parsed tsconfig JSON value.
///
/// Returns the extends path exactly as it appears in the JSON — no resolution.
/// For array values (TS 5.0 multi-extends), returns only the first element.
/// Returns `None` when `extends` is absent or has an unsupported type.
fn extract_extends(value: &serde_json::Value) -> Option<&str> {
    match value.get("extends")? {
        serde_json::Value::String(s) => Some(s.as_str()),
        serde_json::Value::Array(arr) => arr.first()?.as_str(),
        _ => None,
    }
}
