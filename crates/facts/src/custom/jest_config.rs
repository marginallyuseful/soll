//! `JestConfigCollector` — extracts Jest configuration from config files.
//!
//! Recognises `jest.config.{ts,js,mjs,cjs}` source files via [`file_filter`]
//! and `jest.config.json` data files via [`data_file_filter`]. Parsed
//! configuration is stored as a `"jest_config"` annotation in the output.
//! Each [`soll_jest_config::SkippedConfigKey`] is emitted as a [`Diagnostic`]
//! so callers can audit keys that could not be statically extracted.
//!
//! # Integration
//!
//! This collector is registered in
//! [`FactCollectorRegistry::with_defaults`](crate::custom::registry::FactCollectorRegistry::with_defaults)
//! immediately after `JestMockCollector`.
//!
//! [`file_filter`]: JestConfigCollector::file_filter
//! [`data_file_filter`]: JestConfigCollector::data_file_filter

use soll_core::{
    category::Language, AnnotationKey, Diagnostic, DiagnosticBag, ErrorCode, Interner, TypeTag,
};
use soll_jest_config::{parse_js, parse_json};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Typed annotation key for Jest configuration extracted from `jest.config.*` files.
pub const JEST_CONFIG: AnnotationKey<soll_jest_config::JestConfig> =
    AnnotationKey::new("jest_config", TypeTag::JestConfig);

/// Extracts Jest configuration from `jest.config.*` files.
///
/// Operates in two modes depending on the file type:
///
/// - **Source files** (`jest.config.ts`, `.js`, `.mjs`, `.cjs`): matched via
///   [`file_filter`] and parsed by walking the oxc `Program` AST with
///   [`soll_jest_config::parse_js`].
/// - **JSON data files** (`jest.config.json`): matched via [`data_file_filter`]
///   and parsed from the pre-decoded `serde_json::Value` with
///   [`soll_jest_config::parse_json`].
///
/// In both cases the resulting [`JestConfig`] is serialized into the
/// `CollectorOutput.annotations` bag under the key `"jest_config"`.
///
/// [`file_filter`]: JestConfigCollector::file_filter
/// [`data_file_filter`]: JestConfigCollector::data_file_filter
/// [`JestConfig`]: soll_jest_config::JestConfig
#[derive(Debug)]
pub struct JestConfigCollector {
    /// Glob filter for JS/TS source config files.
    ///
    /// Matches `**/jest.config.{ts,js,mjs,cjs}`. The pipeline uses this to
    /// skip the expensive oxc re-parse for files that are not Jest configs.
    file_filter: FileFilter,

    /// Glob filter for JSON data config files.
    ///
    /// Matches `**/jest.config.json`. The pipeline uses this to trigger the
    /// JSON read + parse path in `extract_file_fact`.
    data_file_filter: FileFilter,
}

impl JestConfigCollector {
    /// Creates a new `JestConfigCollector` with its default glob patterns.
    pub fn new() -> Self {
        Self {
            file_filter: FileFilter::Glob(vec![
                "**/jest.config.ts".to_owned(),
                "**/jest.config.js".to_owned(),
                "**/jest.config.mjs".to_owned(),
                "**/jest.config.cjs".to_owned(),
            ]),
            data_file_filter: FileFilter::Glob(vec!["**/jest.config.json".to_owned()]),
        }
    }
}

impl Default for JestConfigCollector {
    /// Returns a new `JestConfigCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for JestConfigCollector {
    /// Human-readable name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "JestConfig"
    }

    /// Languages this collector applies to when processing source files.
    ///
    /// All four JS/TS language variants are included because Jest configs can
    /// be any of TypeScript, JavaScript, TypeScriptReact, or JavaScriptReact.
    fn languages(&self) -> &[Language] {
        &[
            Language::TypeScript,
            Language::JavaScript,
            Language::TypeScriptReact,
            Language::JavaScriptReact,
        ]
    }

    /// Requires the full AST so the JS parser can walk the object expression.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    fn writes_cross_file_annotations(&self) -> &[&'static str] {
        &[JEST_CONFIG.name]
    }

    /// Restricts deep AST parsing to `jest.config.{ts,js,mjs,cjs}` files.
    ///
    /// Files that do not match this filter are not passed to [`collect`],
    /// avoiding unnecessary AST walks on regular source files.
    ///
    /// [`collect`]: JestConfigCollector::collect
    fn file_filter(&self) -> Option<&FileFilter> {
        Some(&self.file_filter)
    }

    /// Returns `true` because a jest `preset` option can name a file with any name.
    ///
    /// `discover_preset_configs` extracts such a file through
    /// [`extract_referenced_file_fact`], and this collector reads its config object.
    ///
    /// [`extract_referenced_file_fact`]: crate::extract::extract_referenced_file_fact
    fn accepts_referenced_file(&self) -> bool {
        true
    }

    /// Opts this collector into JSON data file processing for `jest.config.json`.
    ///
    /// When a file matches this filter, the pipeline reads and parses it as a
    /// `serde_json::Value` and calls [`collect`] with `AstContext::Json`.
    ///
    /// [`collect`]: JestConfigCollector::collect
    fn data_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.data_file_filter)
    }

    /// Extract Jest configuration from the file's AST and store it as an annotation.
    ///
    /// Dispatches on the AST context variant:
    ///
    /// - `AstContext::TypeScript { program, .. }` — calls [`parse_js`] on the oxc
    ///   `Program` AST, covering all JS/TS source config files.
    /// - `AstContext::Json { value }` — calls [`parse_json`] on the pre-parsed
    ///   JSON value, covering `jest.config.json`.
    /// - Any other variant — returns `CollectorOutput::default()` without error.
    ///
    /// After parsing, each [`SkippedConfigKey`] is emitted as a [`Diagnostic`]
    /// with [`ErrorCode::ParseError`] so callers can audit dynamic config values.
    /// The full [`JestConfig`] is then stored under `"jest_config"` in
    /// `CollectorOutput.annotations`.
    ///
    /// [`SkippedConfigKey`]: soll_jest_config::SkippedConfigKey
    /// [`JestConfig`]: soll_jest_config::JestConfig
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let config = match &ctx.ast {
            AstContext::TypeScript { program, .. } => match parse_js(program) {
                Some(c) => c,
                None => return CollectorOutput::default(),
            },
            AstContext::Json { value } => parse_json(value),
            _ => return CollectorOutput::default(),
        };

        // Emit a diagnostic for each key that could not be statically extracted.
        for skipped in &config.skipped {
            let message = format!(
                "jest config key '{}' could not be statically analyzed: {:?}",
                skipped.option, skipped.reason
            );
            diagnostics.push(Diagnostic::new(ErrorCode::ParseError, message));
        }

        let mut output = CollectorOutput::default();
        output.annotations.set(&JEST_CONFIG, &config);
        output
    }
}
