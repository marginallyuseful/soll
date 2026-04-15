//! `BunMockCollector` — detects Bun `mock.module()` calls.
//!
//! Walks the oxc AST to find `mock.module(specifier, factory)` calls and
//! produces `ImportAction::Remove` for each mocked specifier, severing the
//! dependency edge in the import graph. `mock.restore()` is a runtime cleanup
//! call and is intentionally ignored — it does not cancel prior mock actions
//! because test selection must be static.
//!
//! The `mock` identifier can come from an explicit `import { mock } from "bun:test"`
//! or from Bun's auto-injected global — this collector does not distinguish
//! between the two and simply pattern-matches on `mock.module(...)`.

use std::collections::HashMap;

use oxc_ast::ast::{Argument, Expression, Statement};
use soll_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// Detects Bun `mock.module()` calls and severs dependency edges for mocked specifiers.
///
/// Bun's test runner provides `mock.module(specifier, factory)` as the primary
/// module mocking API. When a test file calls `mock.module("./db", ...)`, the
/// real `./db` module is replaced at runtime, so changes to `./db` should not
/// mark this test as affected. This collector emits `ImportAction::Remove` for
/// each such specifier.
///
/// Unlike Jest's more complex mock/unmock/requireActual semantics, Bun only has
/// `mock.module` (mock) and `mock.restore` (restore all). `mock.restore()` is
/// a runtime cleanup call that does not affect static analysis — it is ignored.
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
    ///
    /// Bun test files can be `.ts`, `.tsx`, `.js`, or `.jsx`.
    fn languages(&self) -> &[Language] {
        &[
            Language::TypeScript,
            Language::TypeScriptReact,
            Language::JavaScript,
            Language::JavaScriptReact,
        ]
    }

    /// Requires the full AST to walk call expressions.
    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Walks the AST to find `mock.module(specifier, factory)` calls and
    /// produces `ImportAction::Remove` for each mocked specifier.
    ///
    /// Returns `CollectorOutput::default()` for non-TypeScript AST contexts
    /// or when the source does not contain the substring `"mock"`.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let AstContext::TypeScript { program, .. } = &ctx.ast else {
            return CollectorOutput::default();
        };

        // Early exit: if the source doesn't contain "mock", there can be no
        // mock.module() calls.
        if !ctx.source.contains("mock") {
            return CollectorOutput::default();
        }

        let mut import_actions: HashMap<ModuleSpecifier, ImportAction> = HashMap::new();

        for stmt in &program.body {
            collect_bun_mock_calls_stmt(stmt, interner, &mut import_actions);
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

/// Recursively walks a [`Statement`] to find `mock.module()` calls.
fn collect_bun_mock_calls_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    out: &mut HashMap<ModuleSpecifier, ImportAction>,
) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_bun_mock_calls_expr(&s.expression, interner, out);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_bun_mock_calls_stmt(s, interner, out);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                collect_bun_mock_calls_expr(e, interner, out);
            }
        }
        Statement::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let Some(init) = &declarator.init {
                    collect_bun_mock_calls_expr(init, interner, out);
                }
            }
        }
        Statement::FunctionDeclaration(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_bun_mock_calls_stmt(s, interner, out);
                }
            }
        }
        Statement::IfStatement(i) => {
            collect_bun_mock_calls_expr(&i.test, interner, out);
            collect_bun_mock_calls_stmt(&i.consequent, interner, out);
            if let Some(alt) = &i.alternate {
                collect_bun_mock_calls_stmt(alt, interner, out);
            }
        }
        Statement::ForStatement(f) => {
            collect_bun_mock_calls_stmt(&f.body, interner, out);
        }
        Statement::ForInStatement(f) => {
            collect_bun_mock_calls_expr(&f.right, interner, out);
            collect_bun_mock_calls_stmt(&f.body, interner, out);
        }
        Statement::ForOfStatement(f) => {
            collect_bun_mock_calls_expr(&f.right, interner, out);
            collect_bun_mock_calls_stmt(&f.body, interner, out);
        }
        Statement::WhileStatement(w) => {
            collect_bun_mock_calls_expr(&w.test, interner, out);
            collect_bun_mock_calls_stmt(&w.body, interner, out);
        }
        Statement::DoWhileStatement(d) => {
            collect_bun_mock_calls_stmt(&d.body, interner, out);
            collect_bun_mock_calls_expr(&d.test, interner, out);
        }
        Statement::LabeledStatement(l) => {
            collect_bun_mock_calls_stmt(&l.body, interner, out);
        }
        Statement::TryStatement(t) => {
            for s in &t.block.body {
                collect_bun_mock_calls_stmt(s, interner, out);
            }
            if let Some(handler) = &t.handler {
                for s in &handler.body.body {
                    collect_bun_mock_calls_stmt(s, interner, out);
                }
            }
            if let Some(finalizer) = &t.finalizer {
                for s in &finalizer.body {
                    collect_bun_mock_calls_stmt(s, interner, out);
                }
            }
        }
        _ => {}
    }
}

/// Recursively walks an [`Expression`] to find `mock.module()` calls.
///
/// Detects `mock.module(stringLiteral, ...)` where `mock` is an identifier.
/// Other `mock.*` calls (e.g. `mock.fn()`, `mock.restore()`) are ignored.
fn collect_bun_mock_calls_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    out: &mut HashMap<ModuleSpecifier, ImportAction>,
) {
    match expr {
        Expression::CallExpression(call) => {
            if let Expression::StaticMemberExpression(member) = &call.callee {
                let is_mock_obj = matches!(&member.object,
                    Expression::Identifier(id) if id.name.as_str() == "mock"
                );

                if is_mock_obj && member.property.name.as_str() == "module" {
                    if let Some(Argument::StringLiteral(lit)) = call.arguments.first() {
                        let specifier = ModuleSpecifier::new(interner.intern(lit.value.as_str()));
                        out.insert(specifier, ImportAction::Remove);
                    }
                    // Still recurse into factory argument to find nested mock calls.
                    for arg in call.arguments.iter().skip(1) {
                        collect_bun_mock_calls_arg(arg, interner, out);
                    }
                    return;
                }
            }

            // Not a mock.module() call — recurse into callee and args to find
            // mock calls inside callbacks (describe, it, beforeAll, etc.).
            collect_bun_mock_calls_expr(&call.callee, interner, out);
            for arg in &call.arguments {
                collect_bun_mock_calls_arg(arg, interner, out);
            }
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_bun_mock_calls_stmt(s, interner, out);
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_bun_mock_calls_stmt(s, interner, out);
                }
            }
        }
        Expression::AwaitExpression(aw) => {
            collect_bun_mock_calls_expr(&aw.argument, interner, out);
        }
        Expression::ConditionalExpression(cond) => {
            collect_bun_mock_calls_expr(&cond.test, interner, out);
            collect_bun_mock_calls_expr(&cond.consequent, interner, out);
            collect_bun_mock_calls_expr(&cond.alternate, interner, out);
        }
        Expression::AssignmentExpression(assign) => {
            collect_bun_mock_calls_expr(&assign.right, interner, out);
        }
        Expression::LogicalExpression(logic) => {
            collect_bun_mock_calls_expr(&logic.left, interner, out);
            collect_bun_mock_calls_expr(&logic.right, interner, out);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_bun_mock_calls_expr(e, interner, out);
            }
        }
        Expression::ParenthesizedExpression(paren) => {
            collect_bun_mock_calls_expr(&paren.expression, interner, out);
        }
        _ => {}
    }
}

/// Walks an [`Argument`] looking for `mock.module()` calls.
fn collect_bun_mock_calls_arg(
    arg: &Argument<'_>,
    interner: &mut Interner,
    out: &mut HashMap<ModuleSpecifier, ImportAction>,
) {
    if let Some(expr) = arg.as_expression() {
        collect_bun_mock_calls_expr(expr, interner, out);
    }
}
