//! `ReactLazyCollector` — detects `import()` expression patterns.
//!
//! Walks the oxc AST to find dynamic `import(specifier)` expressions and
//! records the specifier as an additional dependency edge (`DynamicImportRecord`).
//! This replaces the tree-sitter `ReactLazy` built-in template. Unlike the
//! tree-sitter version which needed pattern matching on `call_expression` with
//! an `import` function, oxc exposes a dedicated `ImportExpression` node.
//!
//! Full implementation is delivered in FC-004; this file contains the struct
//! declaration and `FactCollector` impl required by `FactCollectorRegistry::with_defaults`.

use filescope_core::{category::Language, DiagnosticBag, Interner};

use crate::custom::traits::{CollectorContext, CollectorOutput, FactCollector};

/// Detects dynamic `import()` expressions and produces dependency edges.
///
/// Any `import(specifier)` expression with a string-literal specifier is
/// recorded as a [`DynamicImportRecord`](filescope_parser::types::DynamicImportRecord).
/// This collector handles both bare `import('./module')` calls and
/// `React.lazy(() => import('./Component'))` patterns.
#[derive(Debug)]
pub struct ReactLazyCollector;

impl ReactLazyCollector {
    /// Creates a new `ReactLazyCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for ReactLazyCollector {
    /// Returns a new `ReactLazyCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for ReactLazyCollector {
    fn name(&self) -> &str {
        "ReactLazy"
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
