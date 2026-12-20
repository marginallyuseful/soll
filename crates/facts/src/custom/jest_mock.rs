//! `JestMockCollector` — detects `jest.requireActual` calls.
//!
//! Walks the oxc AST to find `jest.requireActual` calls with a string literal
//! and produces an `import_actions` map that adds each target as a dependency
//! edge. The collector never removes an edge: a module that a test imports
//! statically stays a dependency of the test, whether or not the test mocks it.

use std::collections::HashMap;

use oxc_ast::ast::{Argument, Expression, Statement};
use soll_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// Detects Jest calls that name a module and produces import actions.
///
/// The collector only adds edges. It never subtracts one.
///
/// | Call | Effect |
/// |------|--------|
/// | `jest.requireActual(specifier)` | Adds an edge (Add) |
/// | `jest.mock(specifier)` | No action |
/// | `jest.doMock(specifier)` | No action |
/// | `jest.unmock(specifier)` | No action |
/// | `jest.dontMock(specifier)` | No action |
///
/// A mocked module that the test imports statically keeps the static edge.
/// An automock reads the real module and a factory can use the real module,
/// so a change of the target can change the result of the test.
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

/// A single detected `jest.requireActual` call.
#[derive(Debug)]
struct RequireActualRecord {
    specifier: ModuleSpecifier,
    span: Span,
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

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Walks the AST and returns one `ImportAction::Add` per `requireActual` path.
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

        let mut records = Vec::new();

        for stmt in &program.body {
            collect_jest_calls_stmt(stmt, interner, &mut records);
        }

        let mut import_actions = HashMap::new();
        for record in records {
            import_actions.insert(record.specifier, ImportAction::Add { span: record.span });
        }

        CollectorOutput {
            import_actions,
            ..Default::default()
        }
    }
}

// ---------------------------------------------------------------------------
// AST walking helpers
// ---------------------------------------------------------------------------

/// Recursively walks a [`Statement`] to find Jest mock-related calls.
fn collect_jest_calls_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    out: &mut Vec<RequireActualRecord>,
) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_jest_calls_expr(&s.expression, interner, out);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_jest_calls_stmt(s, interner, out);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                collect_jest_calls_expr(e, interner, out);
            }
        }
        Statement::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let Some(init) = &declarator.init {
                    collect_jest_calls_expr(init, interner, out);
                }
            }
        }
        Statement::FunctionDeclaration(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_jest_calls_stmt(s, interner, out);
                }
            }
        }
        Statement::IfStatement(i) => {
            collect_jest_calls_expr(&i.test, interner, out);
            collect_jest_calls_stmt(&i.consequent, interner, out);
            if let Some(alt) = &i.alternate {
                collect_jest_calls_stmt(alt, interner, out);
            }
        }
        Statement::ForStatement(f) => {
            collect_jest_calls_stmt(&f.body, interner, out);
        }
        Statement::ForInStatement(f) => {
            collect_jest_calls_expr(&f.right, interner, out);
            collect_jest_calls_stmt(&f.body, interner, out);
        }
        Statement::ForOfStatement(f) => {
            collect_jest_calls_expr(&f.right, interner, out);
            collect_jest_calls_stmt(&f.body, interner, out);
        }
        Statement::WhileStatement(w) => {
            collect_jest_calls_expr(&w.test, interner, out);
            collect_jest_calls_stmt(&w.body, interner, out);
        }
        Statement::DoWhileStatement(d) => {
            collect_jest_calls_stmt(&d.body, interner, out);
            collect_jest_calls_expr(&d.test, interner, out);
        }
        Statement::LabeledStatement(l) => {
            collect_jest_calls_stmt(&l.body, interner, out);
        }
        Statement::TryStatement(t) => {
            for s in &t.block.body {
                collect_jest_calls_stmt(s, interner, out);
            }
            if let Some(handler) = &t.handler {
                for s in &handler.body.body {
                    collect_jest_calls_stmt(s, interner, out);
                }
            }
            if let Some(finalizer) = &t.finalizer {
                for s in &finalizer.body {
                    collect_jest_calls_stmt(s, interner, out);
                }
            }
        }
        _ => {}
    }
}

/// Recursively walks an [`Expression`] to find Jest mock-related calls.
///
/// Detects `jest.requireActual` when called with a string-literal first
/// argument, and looks for it inside the factory of `jest.mock` and `jest.doMock`.
fn collect_jest_calls_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    out: &mut Vec<RequireActualRecord>,
) {
    match expr {
        Expression::CallExpression(call) => {
            if let Expression::StaticMemberExpression(member) = &call.callee {
                let is_jest_obj = matches!(&member.object,
                    Expression::Identifier(id) if id.name.as_str() == "jest"
                );

                if is_jest_obj {
                    match member.property.name.as_str() {
                        "requireActual" => {
                            if let Some(Argument::StringLiteral(lit)) = call.arguments.first() {
                                out.push(RequireActualRecord {
                                    specifier: ModuleSpecifier::new(
                                        interner.intern(lit.value.as_str()),
                                    ),
                                    span: Span {
                                        start: call.span.start,
                                        end: call.span.end,
                                    },
                                });
                            }
                            return;
                        }
                        "mock" | "doMock" => {
                            for arg in call.arguments.iter().skip(1) {
                                collect_jest_calls_arg(arg, interner, out);
                            }
                            return;
                        }
                        _ => {}
                    }
                }
            }

            // Not a jest.* call — recurse into callee and args to find
            // jest calls inside callbacks (describe, it, beforeAll, etc.).
            collect_jest_calls_expr(&call.callee, interner, out);
            for arg in &call.arguments {
                collect_jest_calls_arg(arg, interner, out);
            }
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_jest_calls_stmt(s, interner, out);
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_jest_calls_stmt(s, interner, out);
                }
            }
        }
        Expression::AwaitExpression(aw) => {
            collect_jest_calls_expr(&aw.argument, interner, out);
        }
        Expression::ConditionalExpression(cond) => {
            collect_jest_calls_expr(&cond.test, interner, out);
            collect_jest_calls_expr(&cond.consequent, interner, out);
            collect_jest_calls_expr(&cond.alternate, interner, out);
        }
        Expression::AssignmentExpression(assign) => {
            collect_jest_calls_expr(&assign.right, interner, out);
        }
        Expression::LogicalExpression(logic) => {
            collect_jest_calls_expr(&logic.left, interner, out);
            collect_jest_calls_expr(&logic.right, interner, out);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_jest_calls_expr(e, interner, out);
            }
        }
        Expression::ParenthesizedExpression(paren) => {
            collect_jest_calls_expr(&paren.expression, interner, out);
        }
        _ => {}
    }
}

/// Walks an [`Argument`] looking for Jest mock-related calls.
fn collect_jest_calls_arg(
    arg: &Argument<'_>,
    interner: &mut Interner,
    out: &mut Vec<RequireActualRecord>,
) {
    if let Some(expr) = arg.as_expression() {
        collect_jest_calls_expr(expr, interner, out);
    }
}
