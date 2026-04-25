//! `CssPipelineCollector` — marks `postcss.config.*` and `tailwind.config.*` files
//! with a `'css_pipeline_config'` annotation.
//!
//! Recognises `postcss.config.{js,cjs,mjs,ts,cts,mts}` and
//! `tailwind.config.{js,cjs,mjs,ts,cts,mts}` source files via
//! [`file_filter`]. Because only the file name matters — no AST walking is
//! required — [`ast_requirement`] returns [`AstRequirement::None`].
//!
//! The annotation is consumed downstream by a CSS pipeline reducer to create
//! config→affected-chunk edges in the import graph so that config changes
//! invalidate every bundle that depends on the corresponding config file.
//!
//! # Integration
//!
//! This collector is registered in
//! [`FactCollectorRegistry::with_defaults`](crate::custom::registry::FactCollectorRegistry::with_defaults)
//! alongside the other built-in collectors.
//!
//! [`file_filter`]: CssPipelineCollector::file_filter
//! [`ast_requirement`]: CssPipelineCollector::ast_requirement

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Typed annotation key written on every `postcss.config.*` and `tailwind.config.*` file.
///
/// The value is always [`CSS_PIPELINE_CONFIG_VALUE`] — a fixed string marker that
/// signals "this file is a CSS pipeline configuration". Downstream reducers can test
/// for presence of this annotation without inspecting the value.
pub const CSS_PIPELINE_CONFIG_KEY: AnnotationKey<String> =
    AnnotationKey::new("css_pipeline_config", TypeTag::String);

/// Marker value stored under [`CSS_PIPELINE_CONFIG_KEY`] on every `postcss.config.*`
/// and `tailwind.config.*` file.
pub const CSS_PIPELINE_CONFIG_VALUE: &str = "css_pipeline_config";

/// Marks `postcss.config.*` and `tailwind.config.*` source files with a
/// `'css_pipeline_config'` annotation.
///
/// Detection is purely filename-based: if the root-relative path matches
/// `**/postcss.config.*` or `**/tailwind.config.*`, the collector sets
/// [`CSS_PIPELINE_CONFIG_KEY`] to [`CSS_PIPELINE_CONFIG_VALUE`]. No AST
/// parsing is needed — the collector works from the [`FileFilter`] match alone.
///
/// The annotation is later consumed by a CSS pipeline reducer to wire the
/// config file into the import graph so config changes propagate to affected
/// chunks.
#[derive(Debug)]
pub struct CssPipelineCollector {
    /// Glob filter for `postcss.config.*` and `tailwind.config.*` source files.
    ///
    /// Matches `**/postcss.config.*` and `**/tailwind.config.*`. The pipeline
    /// uses this to skip processing for files that are not CSS pipeline configs.
    file_filter: FileFilter,
}

impl CssPipelineCollector {
    /// Creates a new `CssPipelineCollector` with its default glob patterns.
    ///
    /// The patterns `**/postcss.config.*` and `**/tailwind.config.*` match all
    /// corresponding config files at any depth in the project, covering `.ts`,
    /// `.js`, `.mjs`, `.mts`, `.cjs`, and `.cts` variants.
    pub fn new() -> Self {
        Self {
            file_filter: FileFilter::Glob(vec![
                "**/postcss.config.*".to_owned(),
                "**/tailwind.config.*".to_owned(),
            ]),
        }
    }
}

impl Default for CssPipelineCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for CssPipelineCollector {
    /// Human-readable name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "CssPipeline"
    }

    /// Languages this collector applies to when processing source files.
    ///
    /// CSS pipeline config files are TypeScript or JavaScript, so both base
    /// variants are included. `.mts`/`.mjs`/`.cts`/`.cjs` files are classified
    /// as `TypeScript` or `JavaScript` by the file classifier, so two variants
    /// are sufficient.
    fn languages(&self) -> &[Language] {
        &[Language::TypeScript, Language::JavaScript]
    }

    /// No AST needed — the annotation is set by filename match alone.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    /// Restricts processing to `**/postcss.config.*` and `**/tailwind.config.*` files.
    ///
    /// When this filter matches a file, [`collect`] is called to set the
    /// marker annotation. Files that do not match are not passed to
    /// [`collect`], avoiding any overhead on regular source files.
    ///
    /// [`collect`]: CssPipelineCollector::collect
    fn file_filter(&self) -> Option<&FileFilter> {
        Some(&self.file_filter)
    }

    /// Set the `css_pipeline_config` marker annotation on the file.
    ///
    /// Because [`file_filter`] already ensures this method is only called for
    /// `postcss.config.*` and `tailwind.config.*` files, the annotation is
    /// always set unconditionally. No AST inspection is needed.
    ///
    /// [`file_filter`]: CssPipelineCollector::file_filter
    fn collect(
        &self,
        _ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let mut output = CollectorOutput::default();
        output.annotations.set(
            &CSS_PIPELINE_CONFIG_KEY,
            &CSS_PIPELINE_CONFIG_VALUE.to_owned(),
        );
        output
    }
}
