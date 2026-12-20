//! `DynamicRequireCollector` — detects `require('./path')` call patterns.
//!
//! Visits each node of the oxc AST to find `require(specifier)`,
//! `require.resolve(specifier)` and `import.meta.resolve(specifier)` calls and
//! records the specifier as an additional dependency edge via
//! `ImportAction::Add`. This replaces the tree-sitter `DynamicRequire`
//! built-in template.

use oxc_ast::ast::{Argument, CallExpression, Expression};
use oxc_ast_visit::{walk, Visit};
use soll_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};

use crate::custom::non_literal::{is_resolve_callee, resolve_call_specifier};
use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// Detects `require('./path')` calls and produces dynamic dependency edges.
///
/// Any `require(specifier)` call with a string-literal specifier is
/// recorded as an `ImportRecord` with `is_dynamic = true` via `ImportAction::Add`
/// so the import graph treats the required module as a real dependency.
///
/// A `require.resolve` or `import.meta.resolve` call records its string literal
/// specifier. When its argument is a template literal that starts with a
/// package name, such as `` import.meta.resolve(`pkg/assets${path}`) ``, the
/// call records an import of the package name, so a lockfile change of the
/// package selects the importers of the module.
///
/// The collector uses the generated `oxc_ast_visit::Visit` walk, so a call gives
/// an edge in every syntactic position.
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

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Visits the entire AST looking for `require(specifier)` calls and for
    /// `require.resolve` and `import.meta.resolve` calls.
    ///
    /// A `require` call is captured when its first argument is a string
    /// literal; `require(someVar)` is ignored because it cannot be statically
    /// resolved.
    ///
    /// Returns `CollectorOutput::default()` for non-TypeScript AST contexts.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let AstContext::TypeScript { program, .. } = &ctx.ast else {
            return CollectorOutput::default();
        };

        let mut visitor = RequireVisitor {
            interner,
            records: Vec::new(),
        };
        visitor.visit_program(program);
        let import_actions = visitor
            .records
            .into_iter()
            .map(|(specifier, span)| (specifier, ImportAction::Add { span }))
            .collect();
        CollectorOutput {
            import_actions,
            ..Default::default()
        }
    }
}

struct RequireVisitor<'i> {
    interner: &'i mut Interner,
    records: Vec<(ModuleSpecifier, Span)>,
}

impl RequireVisitor<'_> {
    fn record(&mut self, specifier: &str, call: &CallExpression<'_>) {
        self.records.push((
            ModuleSpecifier::new(self.interner.intern(specifier)),
            Span {
                start: call.span.start,
                end: call.span.end,
            },
        ));
    }
}

impl<'a> Visit<'a> for RequireVisitor<'_> {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        let first = call.arguments.first();
        if let Expression::Identifier(id) = &call.callee {
            if id.name.as_str() == "require" {
                if let Some(Argument::StringLiteral(literal)) = first {
                    self.record(literal.value.as_str(), call);
                }
            }
        } else if is_resolve_callee(&call.callee) {
            if let Some(specifier) = first
                .and_then(Argument::as_expression)
                .and_then(resolve_call_specifier)
            {
                self.record(specifier, call);
            }
        }
        walk::walk_call_expression(self, call);
    }
}
