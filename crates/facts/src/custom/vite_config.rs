//! `ViteConfigCollector` — marks `vite.config.*` files with a `'vite_config'` annotation.
//!
//! Recognises `vite.config.{ts,js,mjs,mts,cjs,cts}` source files via
//! [`file_filter`]. Because only the file name matters — no AST walking is
//! required — [`ast_requirement`] returns [`AstRequirement::None`].
//!
//! The annotation is consumed downstream by `ViteConfigReducer` (OOB-002) to
//! create chunk→vite.config edges in the import graph so that config changes
//! invalidate every bundle that depends on the corresponding config file.
//!
//! # Integration
//!
//! This collector is registered in
//! [`FactCollectorRegistry::with_defaults`](crate::custom::registry::FactCollectorRegistry::with_defaults)
//! alongside the other built-in collectors.
//!
//! [`file_filter`]: ViteConfigCollector::file_filter
//! [`ast_requirement`]: ViteConfigCollector::ast_requirement

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Typed annotation key written on every `vite.config.*` file.
///
/// The value is always [`VITE_CONFIG_VALUE`] — a fixed string marker that
/// signals "this file is a Vite configuration". Downstream reducers can test
/// for presence of this annotation without inspecting the value.
pub const VITE_CONFIG_KEY: AnnotationKey<String> =
    AnnotationKey::new("vite_config", TypeTag::String);

/// Marker value stored under [`VITE_CONFIG_KEY`] on every `vite.config.*` file.
pub const VITE_CONFIG_VALUE: &str = "vite_config";

/// Marks `vite.config.*` source files with a `'vite_config'` annotation.
///
/// Detection is purely filename-based: if the root-relative path matches
/// `**/vite.config.*`, the collector sets [`VITE_CONFIG_KEY`] to
/// [`VITE_CONFIG_VALUE`]. No AST parsing is needed — the collector works
/// from the [`FileFilter`] match alone.
///
/// The annotation is later consumed by `ViteConfigReducer` to wire the
/// config file into the import graph so config changes propagate to affected
/// chunks.
#[derive(Debug)]
pub struct ViteConfigCollector {
    /// Glob filter for `vite.config.*` source files.
    ///
    /// Matches `**/vite.config.*`. The pipeline uses this to skip processing
    /// for files that are not Vite configs.
    file_filter: FileFilter,
}

impl ViteConfigCollector {
    /// Creates a new `ViteConfigCollector` with its default glob pattern.
    ///
    /// The pattern `**/vite.config.*` matches all `vite.config.*` files at
    /// any depth in the project, covering `.ts`, `.js`, `.mjs`, `.mts`,
    /// `.cjs`, and `.cts` variants.
    pub fn new() -> Self {
        Self {
            file_filter: FileFilter::Glob(vec!["**/vite.config.*".to_owned()]),
        }
    }
}

impl Default for ViteConfigCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for ViteConfigCollector {
    /// Human-readable name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "ViteConfig"
    }

    /// Languages this collector applies to when processing source files.
    ///
    /// Vite config files are TypeScript or JavaScript, so both base variants
    /// are included. `.mts`/`.mjs`/`.cts`/`.cjs` files are classified as
    /// `TypeScript` or `JavaScript` by the file classifier, so two variants
    /// are sufficient.
    fn languages(&self) -> &[Language] {
        &[Language::TypeScript, Language::JavaScript]
    }

    /// No AST needed — the annotation is set by filename match alone.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    /// Restricts processing to `**/vite.config.*` files.
    ///
    /// When this filter matches a file, [`collect`] is called to set the
    /// marker annotation. Files that do not match are not passed to
    /// [`collect`], avoiding any overhead on regular source files.
    ///
    /// [`collect`]: ViteConfigCollector::collect
    fn file_filter(&self) -> Option<&FileFilter> {
        Some(&self.file_filter)
    }

    /// Set the `vite_config` marker annotation on the file.
    ///
    /// Because [`file_filter`] already ensures this method is only called for
    /// `vite.config.*` files, the annotation is always set unconditionally.
    /// No AST inspection is needed.
    ///
    /// [`file_filter`]: ViteConfigCollector::file_filter
    fn collect(
        &self,
        _ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let mut output = CollectorOutput::default();
        output
            .annotations
            .set(&VITE_CONFIG_KEY, &VITE_CONFIG_VALUE.to_owned());
        output
    }
}
