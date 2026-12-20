//! `BunMockCollector` — handles Bun `mock.module()` calls.
//!
//! `mock.module(specifier, factory)` replaces a module at runtime, but a
//! static import of that module still resolves in TypeScript. A collector adds
//! edges and never removes or redirects a static import edge, so this
//! collector emits no import action for `mock.module`.
//!
//! Bun has no `requireActual`-like API of its own. `jest.requireActual` and
//! `vi.importActual` in a Bun test file belong to the Jest and Vitest
//! collectors.

use soll_core::{category::Language, DiagnosticBag, Interner};

use crate::custom::traits::{AstRequirement, CollectorContext, CollectorOutput, FactCollector};

/// Collector for Bun `mock.module()` calls.
///
/// Emits no import action and no annotation. A test that statically imports a
/// module and calls `mock.module` on the same specifier keeps its edge to that
/// module, so a change to the module selects the test.
#[derive(Debug)]
pub struct BunMockCollector;

impl BunMockCollector {
    /// Creates a new `BunMockCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for BunMockCollector {
    /// Returns a new `BunMockCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for BunMockCollector {
    /// Returns `"BunMock"` — used in CLI timing output and diagnostics.
    fn name(&self) -> &str {
        "BunMock"
    }

    /// Applies to all four JS/TS language variants.
    fn languages(&self) -> &[Language] {
        &[
            Language::TypeScript,
            Language::TypeScriptReact,
            Language::JavaScript,
            Language::JavaScriptReact,
        ]
    }

    /// Needs no AST because the collector reads nothing.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    /// Returns an empty output for every file.
    fn collect(
        &self,
        _ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        CollectorOutput::default()
    }
}
