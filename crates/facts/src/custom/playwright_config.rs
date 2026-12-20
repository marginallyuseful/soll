//! `PlaywrightConfigCollector` — marks `playwright.config.*` and well-known
//! Playwright setup/teardown files with typed annotations.
//!
//! Two distinct annotations are produced:
//!
//! * [`PLAYWRIGHT_CONFIG_KEY`] — set on `playwright.config.{ts,js,mjs,mts}`
//!   files.  Downstream reducers use this to wire the config file into the
//!   import graph so that config changes propagate to every test suite that
//!   depends on it.
//!
//! * [`PLAYWRIGHT_SETUP_KEY`] — set on `global-setup.*`,
//!   `global-teardown.*`, and `playwright-global-setup.*` files.  These
//!   files are referenced by `playwright.config` and must be tracked
//!   separately from the config itself.
//!
//! Detection is purely filename-based: the [`file_filter`] restricts which
//! files reach [`collect`], and [`collect`] inspects the final path component
//! to decide which annotation to write.  No AST parsing is required.
//!
//! # Integration
//!
//! This collector is registered in
//! [`FactCollectorRegistry::with_defaults`](crate::custom::registry::FactCollectorRegistry::with_defaults)
//! alongside the other built-in collectors.
//!
//! [`file_filter`]: PlaywrightConfigCollector::file_filter
//! [`collect`]: PlaywrightConfigCollector::collect

use soll_core::{category::Language, AnnotationKey, DiagnosticBag, Interner, TypeTag};

use crate::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};

/// Typed annotation key written on every `playwright.config.*` file.
///
/// The value is always [`PLAYWRIGHT_CONFIG_VALUE`] — a fixed string marker
/// that signals "this file is a Playwright configuration". Downstream
/// reducers can test for presence of this annotation without inspecting the
/// value.
pub const PLAYWRIGHT_CONFIG_KEY: AnnotationKey<String> =
    AnnotationKey::new("playwright_config", TypeTag::String);

/// Marker value stored under [`PLAYWRIGHT_CONFIG_KEY`] on every
/// `playwright.config.*` file.
pub const PLAYWRIGHT_CONFIG_VALUE: &str = "playwright_config";

/// Typed annotation key written on Playwright global-setup and
/// global-teardown files.
///
/// The value is always [`PLAYWRIGHT_SETUP_VALUE`] — a fixed string marker
/// that signals "this file is a Playwright global setup or teardown hook".
pub const PLAYWRIGHT_SETUP_KEY: AnnotationKey<String> =
    AnnotationKey::new("playwright_setup", TypeTag::String);

/// Marker value stored under [`PLAYWRIGHT_SETUP_KEY`] on every
/// `global-setup.*`, `global-teardown.*`, and `playwright-global-setup.*`
/// file.
pub const PLAYWRIGHT_SETUP_VALUE: &str = "playwright_setup";

/// Marks Playwright config and setup/teardown source files with typed
/// annotations.
///
/// Two categories of files are handled:
///
/// 1. **Config files** — `playwright.config.{ts,js,mjs,mts}` receive the
///    [`PLAYWRIGHT_CONFIG_KEY`] annotation.
/// 2. **Setup/teardown files** — `global-setup.*`, `global-teardown.*`, and
///    `playwright-global-setup.*` receive the [`PLAYWRIGHT_SETUP_KEY`]
///    annotation.
///
/// The [`file_filter`] narrows the set of files the pipeline passes to
/// [`collect`]; [`collect`] then inspects the final path component to decide
/// which annotation to set.
///
/// [`file_filter`]: PlaywrightConfigCollector::file_filter
/// [`collect`]: PlaywrightConfigCollector::collect
#[derive(Debug)]
pub struct PlaywrightConfigCollector {
    /// Glob filter covering both playwright config and setup/teardown files.
    ///
    /// The pipeline uses this to skip all files that are not Playwright
    /// config or setup/teardown files, avoiding any per-file overhead.
    file_filter: FileFilter,
}

impl PlaywrightConfigCollector {
    /// Creates a new `PlaywrightConfigCollector` with its default glob
    /// patterns.
    ///
    /// The patterns match:
    /// * `**/playwright.config.*` — Playwright config files in any subdirectory
    /// * `**/global-setup.{ts,js}` — global setup hooks
    /// * `**/global-teardown.{ts,js}` — global teardown hooks
    /// * `**/playwright-global-setup.{ts,js}` — alternative naming for setup hooks
    pub fn new() -> Self {
        Self {
            file_filter: FileFilter::Glob(vec![
                "**/playwright.config.*".to_owned(),
                "**/global-setup.ts".to_owned(),
                "**/global-setup.js".to_owned(),
                "**/global-teardown.ts".to_owned(),
                "**/global-teardown.js".to_owned(),
                "**/playwright-global-setup.ts".to_owned(),
                "**/playwright-global-setup.js".to_owned(),
            ]),
        }
    }
}

impl Default for PlaywrightConfigCollector {
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for PlaywrightConfigCollector {
    /// Human-readable name used in timing output and diagnostics.
    fn name(&self) -> &str {
        "PlaywrightConfig"
    }

    /// Languages this collector applies to when processing source files.
    ///
    /// Playwright config and setup/teardown files are TypeScript or
    /// JavaScript.  Both base variants are included; `.mts`/`.mjs` files are
    /// classified as `TypeScript` or `JavaScript` by the file classifier.
    fn languages(&self) -> &[Language] {
        &[Language::TypeScript, Language::JavaScript]
    }

    /// No AST needed — annotations are set by filename inspection alone.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    fn writes_cross_file_annotations(&self) -> &[&'static str] {
        &[PLAYWRIGHT_CONFIG_KEY.name, PLAYWRIGHT_SETUP_KEY.name]
    }

    /// Restricts processing to Playwright config and setup/teardown files.
    ///
    /// When this filter matches a file, [`collect`] is called to determine
    /// which annotation to set. Files that do not match are not passed to
    /// [`collect`], avoiding any per-file overhead on regular source files.
    ///
    /// [`collect`]: PlaywrightConfigCollector::collect
    fn file_filter(&self) -> Option<&FileFilter> {
        Some(&self.file_filter)
    }

    /// Sets the appropriate Playwright annotation based on the filename.
    ///
    /// Inspects the final component of `ctx.path` (forward-slash separated):
    ///
    /// * Starts with `"playwright.config"` → sets [`PLAYWRIGHT_CONFIG_KEY`]
    /// * Starts with `"global-setup"`, `"global-teardown"`, or
    ///   `"playwright-global-setup"` → sets [`PLAYWRIGHT_SETUP_KEY`]
    ///
    /// If the filename matches neither prefix (which should not happen when
    /// the file has passed through [`file_filter`]), no annotation is set and
    /// an empty output is returned.
    ///
    /// [`file_filter`]: PlaywrightConfigCollector::file_filter
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let mut output = CollectorOutput::default();

        let filename = ctx.path.as_str().rsplit('/').next().unwrap_or("");

        if filename.starts_with("playwright.config") {
            output
                .annotations
                .set(&PLAYWRIGHT_CONFIG_KEY, &PLAYWRIGHT_CONFIG_VALUE.to_owned());
        } else if filename.starts_with("global-setup")
            || filename.starts_with("global-teardown")
            || filename.starts_with("playwright-global-setup")
        {
            output
                .annotations
                .set(&PLAYWRIGHT_SETUP_KEY, &PLAYWRIGHT_SETUP_VALUE.to_owned());
        }

        output
    }
}
