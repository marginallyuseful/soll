//! `JestMockCollector` — detects `jest.mock('./path')` call patterns.
//!
//! Walks the oxc AST to find `jest.mock(specifier)` calls and records the
//! specifier as an additional dependency edge (`DynamicImportRecord`). This
//! replaces the tree-sitter `JestMock` built-in template.
//!
//! Full implementation is delivered in FC-003; this file contains the struct
//! declaration and `FactCollector` impl required by `FactCollectorRegistry::with_defaults`.

use filescope_core::{category::Language, DiagnosticBag, Interner};

use crate::custom::traits::{CollectorContext, CollectorOutput, FactCollector};

/// Detects `jest.mock('./path')` calls and produces dynamic dependency edges.
///
/// Any `jest.mock(specifier)` call with a string-literal specifier is
/// recorded as a [`DynamicImportRecord`](filescope_parser::types::DynamicImportRecord)
/// so the import graph treats the mocked module as a real dependency of the
/// test file.
#[derive(Debug)]
pub struct JestMockCollector;

impl JestMockCollector {
    /// Creates a new `JestMockCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for JestMockCollector {
    /// Returns a new `JestMockCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for JestMockCollector {
    fn name(&self) -> &str {
        "JestMock"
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
