//! `VitestMockCollector` — detects Vitest mock/unmock/importActual/importMock patterns.
//!
//! Visits each node of the oxc AST to find `vi.mock`, `vi.doMock`, `vi.unmock`,
//! `vi.doUnmock`, `vi.importActual`, and `vi.importMock` calls. Each call with
//! a literal path gives a dependency edge from the test file to the target.

use oxc_ast::ast::{Argument, CallExpression, Expression};
use oxc_ast_visit::{walk, Visit};
use oxc_span::GetSpan;
use soll_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};

use crate::custom::non_literal::{
    literal_specifier, NonLiteralSpecifier, NON_LITERAL_VITEST_MOCKS,
};
use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// Detects Vitest mock-related calls and produces import actions.
///
/// Each of the six Vitest mock APIs names a module that the test depends on:
/// a factory replaces only the exports that it lists, an automock reads the
/// real module, and a change of the target can change the test result. Each
/// call with a literal path gives `ImportAction::Add`. No call removes an edge.
///
/// A path that is not a string literal is recorded under
/// [`NON_LITERAL_VITEST_MOCKS`], which gives an unresolved-import diagnostic.
#[derive(Debug)]
pub struct VitestMockCollector;

impl VitestMockCollector {
    /// Creates a new `VitestMockCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for VitestMockCollector {
    /// Returns a new `VitestMockCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

const VITEST_MODULE_CALLS: [&str; 6] = [
    "mock",
    "doMock",
    "unmock",
    "doUnmock",
    "importActual",
    "importMock",
];

impl FactCollector for VitestMockCollector {
    fn name(&self) -> &str {
        "VitestMock"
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

    /// Visits the full AST and returns one `ImportAction::Add` per literal path.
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

        let mut visitor = VitestCallVisitor {
            source: ctx.source,
            interner,
            literal: Vec::new(),
            non_literal: Vec::new(),
        };
        visitor.visit_program(program);
        let VitestCallVisitor {
            literal,
            non_literal,
            ..
        } = visitor;

        let mut output = CollectorOutput::default();
        for (specifier, span) in literal {
            output
                .import_actions
                .insert(specifier, ImportAction::Add { span });
        }
        if !non_literal.is_empty() {
            output
                .annotations
                .set(&NON_LITERAL_VITEST_MOCKS, &non_literal);
        }
        output
    }
}

struct VitestCallVisitor<'s, 'i> {
    source: &'s str,
    interner: &'i mut Interner,
    literal: Vec<(ModuleSpecifier, Span)>,
    non_literal: Vec<NonLiteralSpecifier>,
}

fn vitest_module_call(call: &CallExpression<'_>) -> Option<&'static str> {
    let Expression::StaticMemberExpression(member) = call.callee.get_inner_expression() else {
        return None;
    };
    let Expression::Identifier(object) = member.object.get_inner_expression() else {
        return None;
    };
    if object.name.as_str() != "vi" {
        return None;
    }
    VITEST_MODULE_CALLS
        .into_iter()
        .find(|name| *name == member.property.name.as_str())
}

fn literal_path<'a>(argument: &'a Argument<'_>) -> Option<&'a str> {
    let expression = argument.as_expression()?;
    match expression.get_inner_expression() {
        Expression::ImportExpression(import) => literal_specifier(&import.source),
        expression => literal_specifier(expression),
    }
}

fn import_call_span(argument: &Argument<'_>) -> Option<oxc_span::Span> {
    match argument.as_expression()?.get_inner_expression() {
        Expression::ImportExpression(import) => Some(import.span),
        _ => None,
    }
}

impl<'a> Visit<'a> for VitestCallVisitor<'_, '_> {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        if let (Some(name), Some(argument)) = (vitest_module_call(call), call.arguments.first()) {
            let span = Span {
                start: call.span.start,
                end: call.span.end,
            };
            match literal_path(argument) {
                Some(path) => self
                    .literal
                    .push((ModuleSpecifier::new(self.interner.intern(path)), span)),
                None => self.non_literal.push(
                    NonLiteralSpecifier::at(
                        self.source,
                        span,
                        &format!("vi.{name}"),
                        argument.span(),
                    )
                    .with_import_argument(import_call_span(argument)),
                ),
            }
        }
        walk::walk_call_expression(self, call);
    }
}
