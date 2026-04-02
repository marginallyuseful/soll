//! `DynamicRequireCollector` — detects `require('./path')` call patterns.
//!
//! Walks the oxc AST to find `require(specifier)` calls and records the
//! specifier as an additional dependency edge (`DynamicImportRecord`). This
//! replaces the tree-sitter `DynamicRequire` built-in template.
//!
//! Full implementation is delivered in FC-004; this file contains the struct
//! declaration and `FactCollector` impl required by `FactCollectorRegistry::with_defaults`.

use filescope_core::{category::Language, DiagnosticBag, Interner};

use crate::custom::traits::{CollectorContext, CollectorOutput, FactCollector};

/// Detects `require('./path')` calls and produces dynamic dependency edges.
///
/// Any `require(specifier)` call with a string-literal specifier is
/// recorded as a [`DynamicImportRecord`](filescope_parser::types::DynamicImportRecord)
/// so the import graph treats the required module as a real dependency.
#[derive(Debug)]
pub struct DynamicRequireCollector;

impl DynamicRequireCollector {
    /// Creates a new `DynamicRequireCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for DynamicRequireCollector {
    /// Returns a new `DynamicRequireCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for DynamicRequireCollector {
    fn name(&self) -> &str {
        "DynamicRequire"
    }

    fn languages(&self) -> &[Language] {
        &[
            Language::TypeScript,
            Language::TypeScriptReact,
            Language::JavaScript,
            Language::JavaScriptReact,
        ]
    }

    fn collect(
        &self,
        _ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        CollectorOutput::default()
    }
}
