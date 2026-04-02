//! `TestCaseCollector` — detects `describe`, `it`, and `test` call patterns.
//!
//! Walks the oxc AST to find test framework calls and records the test name
//! plus which imported symbols are referenced inside the callback. This
//! replaces the inline `extract_test_cases` function that was previously
//! hardcoded in `parse_typescript`.
//!
//! Full implementation is delivered in FC-002; this file contains the struct
//! declaration and `FactCollector` impl required by `FactCollectorRegistry::with_defaults`.

use filescope_core::{category::Language, DiagnosticBag, Interner};

use crate::custom::traits::{CollectorContext, CollectorOutput, FactCollector};

/// Detects `describe`, `it`, and `test` calls in TypeScript/JavaScript source.
///
/// Produces [`TestCaseRecord`](filescope_parser::types::TestCaseRecord) entries
/// for every top-level and nested test block found. For each record it also
/// records which imported symbols are referenced inside the test callback,
/// enabling the graph to determine which tests are affected by a symbol change.
#[derive(Debug)]
pub struct TestCaseCollector;

impl TestCaseCollector {
    /// Creates a new `TestCaseCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for TestCaseCollector {
    /// Returns a new `TestCaseCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for TestCaseCollector {
    fn name(&self) -> &str {
        "TestCase"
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
