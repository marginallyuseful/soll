//! `JestMockCollector` — detects `jest.mock('./path')` call patterns.
//!
//! Walks the oxc AST to find `jest.mock(specifier)` calls and records the
//! specifier as an additional dependency edge (`DynamicImportRecord`). This
//! replaces the tree-sitter `JestMock` built-in template.

use filescope_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};
use filescope_parser::types::DynamicImportRecord;
use oxc_ast::ast::{Argument, Expression, Statement};

use crate::custom::traits::{AstRequirement, CollectorContext, CollectorOutput, FactCollector};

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

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Walk the entire oxc AST looking for `jest.mock(specifier)` calls.
    ///
    /// For each match where the specifier is a string literal, a
    /// [`DynamicImportRecord`] is produced so the graph treats the mocked
    /// module as a real import edge of the test file.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let mut dynamic_imports = Vec::new();

        for stmt in &ctx.program.body {
            collect_jest_mocks_stmt(stmt, interner, &mut dynamic_imports);
        }

        CollectorOutput {
            dynamic_imports,
            ..Default::default()
        }
    }
}

/// Recursively walks a [`Statement`] to find `jest.mock(specifier)` calls.
///
/// `jest.mock` can appear at the top level, inside describe/it callbacks,
/// in variable declarations, and similar positions, so full recursive descent
/// is required to capture all occurrences.
fn collect_jest_mocks_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    out: &mut Vec<DynamicImportRecord>,
) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_jest_mocks_expr(&s.expression, interner, out);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_jest_mocks_stmt(s, interner, out);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                collect_jest_mocks_expr(e, interner, out);
            }
        }
        Statement::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let Some(init) = &declarator.init {
                    collect_jest_mocks_expr(init, interner, out);
                }
            }
        }
        Statement::FunctionDeclaration(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_jest_mocks_stmt(s, interner, out);
                }
            }
        }
        Statement::IfStatement(i) => {
            collect_jest_mocks_expr(&i.test, interner, out);
            collect_jest_mocks_stmt(&i.consequent, interner, out);
            if let Some(alt) = &i.alternate {
                collect_jest_mocks_stmt(alt, interner, out);
            }
        }
        Statement::ForStatement(f) => {
            collect_jest_mocks_stmt(&f.body, interner, out);
        }
        Statement::ForInStatement(f) => {
            collect_jest_mocks_expr(&f.right, interner, out);
            collect_jest_mocks_stmt(&f.body, interner, out);
        }
        Statement::ForOfStatement(f) => {
            collect_jest_mocks_expr(&f.right, interner, out);
            collect_jest_mocks_stmt(&f.body, interner, out);
        }
        Statement::WhileStatement(w) => {
            collect_jest_mocks_expr(&w.test, interner, out);
            collect_jest_mocks_stmt(&w.body, interner, out);
        }
        Statement::DoWhileStatement(d) => {
            collect_jest_mocks_stmt(&d.body, interner, out);
            collect_jest_mocks_expr(&d.test, interner, out);
        }
        Statement::LabeledStatement(l) => {
            collect_jest_mocks_stmt(&l.body, interner, out);
        }
        Statement::TryStatement(t) => {
            for s in &t.block.body {
                collect_jest_mocks_stmt(s, interner, out);
            }
            if let Some(handler) = &t.handler {
                for s in &handler.body.body {
                    collect_jest_mocks_stmt(s, interner, out);
                }
            }
            if let Some(finalizer) = &t.finalizer {
                for s in &finalizer.body {
                    collect_jest_mocks_stmt(s, interner, out);
                }
            }
        }
        _ => {}
    }
}

/// Recursively walks an [`Expression`] to find `jest.mock(specifier)` calls.
///
/// When a `CallExpression` is found whose callee is a `StaticMemberExpression`
/// with `object = Identifier("jest")` and `property = "mock"`, and whose
/// first argument is a `StringLiteral`, a [`DynamicImportRecord`] is emitted.
fn collect_jest_mocks_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    out: &mut Vec<DynamicImportRecord>,
) {
    match expr {
        Expression::CallExpression(call) => {
            // Check whether this is a `jest.mock(...)` call.
            if let Expression::StaticMemberExpression(member) = &call.callee {
                let is_jest_obj = matches!(&member.object,
                    Expression::Identifier(id) if id.name.as_str() == "jest"
                );
                let is_mock_prop = member.property.name.as_str() == "mock";

                if is_jest_obj && is_mock_prop {
                    // Only capture a string-literal specifier; computed args are ignored.
                    if let Some(Argument::StringLiteral(lit)) = call.arguments.first() {
                        out.push(DynamicImportRecord {
                            specifier: ModuleSpecifier::new(interner.intern(lit.value.as_str())),
                            span: Span {
                                start: call.span.start,
                                end: call.span.end,
                            },
                        });
                    }
                    // Even when the first arg is not a string, do not recurse
                    // into callee/args as jest.mock does not itself nest mocks.
                    return;
                }
            }

            // For all other call expressions, recurse into callee and args
            // so we catch jest.mock calls inside callbacks (describe, it, etc.).
            collect_jest_mocks_expr(&call.callee, interner, out);
            for arg in &call.arguments {
                collect_jest_mocks_arg(arg, interner, out);
            }
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_jest_mocks_stmt(s, interner, out);
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_jest_mocks_stmt(s, interner, out);
                }
            }
        }
        Expression::AwaitExpression(aw) => {
            collect_jest_mocks_expr(&aw.argument, interner, out);
        }
        Expression::ConditionalExpression(cond) => {
            collect_jest_mocks_expr(&cond.test, interner, out);
            collect_jest_mocks_expr(&cond.consequent, interner, out);
            collect_jest_mocks_expr(&cond.alternate, interner, out);
        }
        Expression::AssignmentExpression(assign) => {
            collect_jest_mocks_expr(&assign.right, interner, out);
        }
        Expression::LogicalExpression(logic) => {
            collect_jest_mocks_expr(&logic.left, interner, out);
            collect_jest_mocks_expr(&logic.right, interner, out);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_jest_mocks_expr(e, interner, out);
            }
        }
        Expression::ParenthesizedExpression(paren) => {
            collect_jest_mocks_expr(&paren.expression, interner, out);
        }
        _ => {}
    }
}

/// Walks an [`Argument`] looking for `jest.mock` calls.
///
/// Arguments in call expressions may themselves be expressions (arrow
/// functions, etc.) that contain nested `jest.mock` calls.
fn collect_jest_mocks_arg(
    arg: &Argument<'_>,
    interner: &mut Interner,
    out: &mut Vec<DynamicImportRecord>,
) {
    if let Some(expr) = arg.as_expression() {
        collect_jest_mocks_expr(expr, interner, out);
    }
}
