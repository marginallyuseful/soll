//! `VitestConfigCollector` — extracts Vitest configuration from config and workspace files.
//!
//! Recognises `vitest.config.{ts,js,mjs,cjs,mts}` and
//! `vitest.workspace.{ts,js,mjs,cjs,mts}` source files via [`file_filter`],
//! and `vitest.workspace.json` data files via [`data_file_filter`]. Parsed
//! configuration is stored as either a `"vitest_config"` or `"vitest_workspace"`
//! annotation in the output, depending on whether the filename contains "workspace".
//!
//! Each [`soll_vitest_config::SkippedConfigKey`] is emitted as a [`Diagnostic`]
//! so callers can audit keys that could not be statically extracted.
//!
//! # Integration
//!
//! This collector is registered in
//! [`FactCollectorRegistry::with_defaults`](crate::custom::registry::FactCollectorRegistry::with_defaults)
//! immediately after `JestConfigCollector`.
//!
//! [`file_filter`]: VitestConfigCollector::file_filter
//! [`data_file_filter`]: VitestConfigCollector::data_file_filter

use soll_core::{
    category::Language, AnnotationKey, Diagnostic, DiagnosticBag, ErrorCode, Interner, TypeTag,
};
use soll_vitest_config::{parse_js, parse_workspace_js, parse_workspace_json};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Typed annotation key for Vitest configuration extracted from `vitest.config.*` files.
pub const VITEST_CONFIG: AnnotationKey<soll_vitest_config::VitestConfig> =
    AnnotationKey::new("vitest_config", TypeTag::VitestConfig);

/// Typed annotation key for Vitest workspace configuration extracted from `vitest.workspace.*` files.
pub const VITE_CONFIG_ALIASES: AnnotationKey<soll_vitest_config::VitestConfig> =
    AnnotationKey::new("vite_config_aliases", TypeTag::VitestConfig);

pub const VITEST_WORKSPACE: AnnotationKey<soll_vitest_config::VitestWorkspace> =
    AnnotationKey::new("vitest_workspace", TypeTag::VitestWorkspace);

/// Name of the per-file alias map annotation that the Vitest reducer derives
/// from the output of [`VitestConfigCollector`].
pub const VITEST_ALIASES_NAME: &str = "vitest_aliases";

/// Extracts Vitest configuration from `vitest.config.*` and `vitest.workspace.*` files.
///
/// Operates in three modes depending on the file type and name:
///
/// - **Config source files** (`vitest.config.ts`, `.js`, `.mjs`, `.cjs`, `.mts`): matched
///   via [`file_filter`] and parsed by walking the oxc `Program` AST with
///   [`soll_vitest_config::parse_js`]. Result is stored under `"vitest_config"`.
/// - **Workspace source files** (`vitest.workspace.ts`, `.js`, `.mjs`, `.cjs`, `.mts`):
///   matched via [`file_filter`] and parsed with
///   [`soll_vitest_config::parse_workspace_js`]. Result is stored under `"vitest_workspace"`.
/// - **JSON workspace data files** (`vitest.workspace.json`): matched via
///   [`data_file_filter`] and parsed from the pre-decoded `serde_json::Value`
///   with [`soll_vitest_config::parse_workspace_json`]. Result is stored under
///   `"vitest_workspace"`.
///
/// [`file_filter`]: VitestConfigCollector::file_filter
/// [`data_file_filter`]: VitestConfigCollector::data_file_filter
#[derive(Debug)]
pub struct VitestConfigCollector {
    /// Glob filter for JS/TS source config and workspace files.
    ///
    /// Matches `**/vitest.config.{ts,js,mjs,cjs,mts}` and
    /// `**/vitest.workspace.{ts,js,mjs,cjs,mts}`. The pipeline uses this to
    /// skip the expensive oxc re-parse for files that are not Vitest configs.
    file_filter: FileFilter,

    /// Glob filter for JSON data workspace files.
    ///
    /// Matches `**/vitest.workspace.json`. The pipeline uses this to trigger
    /// the JSON read + parse path in `extract_file_fact`.
    data_file_filter: FileFilter,
}

impl VitestConfigCollector {
    /// Creates a new `VitestConfigCollector` with its default glob patterns.
    pub fn new() -> Self {
        Self {
            file_filter: FileFilter::Glob(vec![
                "**/vitest.config.ts".to_owned(),
                "**/vitest.config.js".to_owned(),
                "**/vitest.config.mjs".to_owned(),
                "**/vitest.config.cjs".to_owned(),
                "**/vitest.config.mts".to_owned(),
                "**/vitest.workspace.ts".to_owned(),
                "**/vitest.workspace.js".to_owned(),
                "**/vitest.workspace.mjs".to_owned(),
                "**/vitest.workspace.cjs".to_owned(),
                "**/vitest.workspace.mts".to_owned(),
                "**/vite.config.ts".to_owned(),
                "**/vite.config.js".to_owned(),
                "**/vite.config.mjs".to_owned(),
                "**/vite.config.cjs".to_owned(),
                "**/vite.config.mts".to_owned(),
            ]),
            data_file_filter: FileFilter::Glob(vec!["**/vitest.workspace.json".to_owned()]),
        }
    }
}

impl Default for VitestConfigCollector {
    /// Returns a new `VitestConfigCollector` with default glob patterns.
    fn default() -> Self {
        Self::new()
    }
}

/// Returns `true` when the path contains "workspace" in the filename stem,
/// indicating a `vitest.workspace.*` file rather than a `vitest.config.*` file.
///
/// This determines whether to parse as a workspace definition (array of project
/// globs/configs) or as a standard Vitest config (object with test options).
fn is_workspace_path(path: &soll_core::RootRelativePath) -> bool {
    let s = path.as_str();
    // Check the filename component for "workspace"
    s.rsplit('/')
        .next()
        .is_some_and(|f| f.contains("workspace"))
}

fn is_vite_config_path(path: &soll_core::RootRelativePath) -> bool {
    path.as_str()
        .rsplit('/')
        .next()
        .is_some_and(|f| f.starts_with("vite.config."))
}

impl FactCollector for VitestConfigCollector {
    /// Human-readable name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "VitestConfig"
    }

    /// Languages this collector applies to when processing source files.
    ///
    /// All four JS/TS language variants are included because Vitest configs can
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
        &[
            VITEST_CONFIG.name,
            VITEST_WORKSPACE.name,
            VITEST_ALIASES_NAME,
        ]
    }

    /// Restricts deep AST parsing to `vitest.config.*` and `vitest.workspace.*` files.
    ///
    /// Files that do not match this filter are not passed to [`collect`],
    /// avoiding unnecessary AST walks on regular source files.
    ///
    /// [`collect`]: VitestConfigCollector::collect
    fn file_filter(&self) -> Option<&FileFilter> {
        Some(&self.file_filter)
    }

    /// Opts this collector into JSON data file processing for `vitest.workspace.json`.
    ///
    /// When a file matches this filter, the pipeline reads and parses it as a
    /// `serde_json::Value` and calls [`collect`] with `AstContext::Json`.
    ///
    /// [`collect`]: VitestConfigCollector::collect
    fn data_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.data_file_filter)
    }

    /// Extract Vitest configuration from the file's AST and store it as an annotation.
    ///
    /// Dispatches on the AST context variant and the filename:
    ///
    /// - `AstContext::TypeScript { program, .. }` with a "workspace" filename — calls
    ///   [`parse_workspace_js`] and stores the result as `"vitest_workspace"`.
    /// - `AstContext::TypeScript { program, .. }` with a "config" filename — calls
    ///   [`parse_js`] and stores the result as `"vitest_config"`.
    /// - `AstContext::Json { value }` — calls [`parse_workspace_json`] on the pre-parsed
    ///   JSON value (only `vitest.workspace.json` matches the data file filter) and
    ///   stores the result as `"vitest_workspace"`.
    /// - Any other variant — returns `CollectorOutput::default()` without error.
    ///
    /// After parsing, each [`SkippedConfigKey`] is emitted as a [`Diagnostic`]
    /// with [`ErrorCode::ParseError`] so callers can audit dynamic config values.
    ///
    /// [`SkippedConfigKey`]: soll_vitest_config::SkippedConfigKey
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        // Guard: only process files matching our file_filter or data_file_filter.
        // The pipeline calls all collectors for any file that needs deep parsing,
        // so we must reject non-vitest-config files (e.g. jest.config.ts) here
        // to avoid producing spurious vitest_config annotations.
        let matches_source = self.file_filter.matches(ctx.path);
        let matches_data = self.data_file_filter.matches(ctx.path);
        if !matches_source && !matches_data {
            return CollectorOutput::default();
        }

        match &ctx.ast {
            AstContext::TypeScript { program, .. } => {
                if is_vite_config_path(ctx.path) {
                    let mut output = CollectorOutput::default();
                    if let Some(config) = parse_js(program) {
                        if !config.test_aliases.is_empty() || !config.resolve_aliases.is_empty() {
                            output.annotations.set(&VITE_CONFIG_ALIASES, &config);
                        }
                    }
                    output
                } else if is_workspace_path(ctx.path) {
                    let workspace = match parse_workspace_js(program) {
                        Some(w) => w,
                        None => return CollectorOutput::default(),
                    };

                    emit_workspace_diagnostics(&workspace, diagnostics);

                    let mut output = CollectorOutput::default();
                    output.annotations.set(&VITEST_WORKSPACE, &workspace);
                    output
                } else {
                    let config = match parse_js(program) {
                        Some(c) => c,
                        None => return CollectorOutput::default(),
                    };

                    emit_config_diagnostics(&config, diagnostics);

                    let mut output = CollectorOutput::default();
                    output.annotations.set(&VITEST_CONFIG, &config);
                    output
                }
            }
            AstContext::Json { value } => {
                let workspace = parse_workspace_json(value);

                emit_workspace_diagnostics(&workspace, diagnostics);

                let mut output = CollectorOutput::default();
                output.annotations.set(&VITEST_WORKSPACE, &workspace);
                output
            }
            _ => CollectorOutput::default(),
        }
    }
}

/// Emits a diagnostic for each skipped config key in a [`VitestConfig`].
///
/// This centralises diagnostic emission for config files, avoiding duplication
/// between the TypeScript and JSON parse paths.
fn emit_config_diagnostics(
    config: &soll_vitest_config::VitestConfig,
    diagnostics: &mut DiagnosticBag,
) {
    for skipped in &config.skipped {
        let message = format!(
            "vitest config key '{}' could not be statically analyzed: {:?}",
            skipped.option, skipped.reason
        );
        diagnostics.push(Diagnostic::new(ErrorCode::ParseError, message));
    }
}

/// Emits a diagnostic for each skipped entry in a [`VitestWorkspace`].
///
/// This centralises diagnostic emission for workspace files, covering both
/// JS/TS and JSON workspace formats.
fn emit_workspace_diagnostics(
    workspace: &soll_vitest_config::VitestWorkspace,
    diagnostics: &mut DiagnosticBag,
) {
    for skipped in &workspace.skipped {
        let message = format!(
            "vitest workspace entry '{}' could not be statically analyzed: {:?}",
            skipped.option, skipped.reason
        );
        diagnostics.push(Diagnostic::new(ErrorCode::ParseError, message));
    }
}
