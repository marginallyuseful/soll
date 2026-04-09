//! `JestMockCollector` — detects Jest mock/unmock/requireActual patterns.
//!
//! Walks the oxc AST to find `jest.mock`, `jest.doMock`, `jest.unmock`,
//! `jest.dontMock`, and `jest.requireActual` calls. Produces an
//! `import_actions` map that tells the pipeline which specifiers to sever
//! (mocked modules) and which to preserve as real dependencies
//! (`requireActual` targets).

use std::collections::HashMap;

use filescope_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};
use oxc_ast::ast::{Argument, Expression, Statement};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// Detects Jest mock-related calls and produces import actions.
///
/// Walks the full AST to find all five Jest mock APIs:
///
/// | Call | Effect |
/// |------|--------|
/// | `jest.mock(specifier)` | Severs the edge (Remove) |
/// | `jest.doMock(specifier)` | Severs the edge (Remove) |
/// | `jest.unmock(specifier)` | Cancels a prior mock |
/// | `jest.dontMock(specifier)` | Cancels a prior doMock |
/// | `jest.requireActual(specifier)` | Preserves the edge (Add), always wins |
///
/// The collector computes the net action per specifier internally:
/// `removed = (mocked ∪ doMocked) − unmocked − dontMocked − requireActual'd`
///
/// Only the final verdict is returned in `import_actions`.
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

/// Internal classification of a detected Jest call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JestCallKind {
    Mock,
    DoMock,
    Unmock,
    DontMock,
    RequireActual,
}

/// A single detected Jest mock-related call.
#[derive(Debug)]
struct JestCallRecord {
    kind: JestCallKind,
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

    /// Walks the AST, collects all Jest mock-related calls, then resolves
    /// them into a single `import_actions` map with one verdict per specifier.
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

        let import_actions = resolve_actions(records);

        CollectorOutput {
            import_actions,
            ..Default::default()
        }
    }
}

/// Resolves a list of detected Jest calls into a final `import_actions` map.
///
/// For each specifier, the resolution rules are:
/// 1. `requireActual` always wins → `Add`
/// 2. `unmock` / `dontMock` cancels a prior `mock` / `doMock` → entry removed
/// 3. `mock` / `doMock` without cancellation → `Remove`
fn resolve_actions(records: Vec<JestCallRecord>) -> HashMap<ModuleSpecifier, ImportAction> {
    /// Per-specifier state tracking which Jest calls were seen.
    struct SpecifierState {
        mocked: bool,
        unmocked: bool,
        require_actual: bool,
        /// Span of the last relevant call (used for Add actions).
        last_span: Span,
    }

    let mut states: HashMap<ModuleSpecifier, SpecifierState> = HashMap::new();

    for record in records {
        let state = states.entry(record.specifier).or_insert(SpecifierState {
            mocked: false,
            unmocked: false,
            require_actual: false,
            last_span: record.span,
        });
        state.last_span = record.span;

        match record.kind {
            JestCallKind::Mock | JestCallKind::DoMock => {
                state.mocked = true;
            }
            JestCallKind::Unmock | JestCallKind::DontMock => {
                state.unmocked = true;
            }
            JestCallKind::RequireActual => {
                state.require_actual = true;
            }
        }
    }

    let mut actions = HashMap::new();
    for (specifier, state) in states {
        if state.require_actual {
            // requireActual always wins — preserve the dependency edge.
            actions.insert(
                specifier,
                ImportAction::Add {
                    span: state.last_span,
                },
            );
        } else if state.mocked && !state.unmocked {
            // Mocked without cancellation — sever the edge.
            actions.insert(specifier, ImportAction::Remove);
        }
        // If unmocked cancels mocked, no action needed — static import stays.
    }
    actions
}

// ---------------------------------------------------------------------------
// AST walking helpers
// ---------------------------------------------------------------------------

/// Recursively walks a [`Statement`] to find Jest mock-related calls.
fn collect_jest_calls_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    out: &mut Vec<JestCallRecord>,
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
/// Detects `jest.mock`, `jest.doMock`, `jest.unmock`, `jest.dontMock`,
/// and `jest.requireActual` when called with a string-literal first argument.
fn collect_jest_calls_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    out: &mut Vec<JestCallRecord>,
) {
    match expr {
        Expression::CallExpression(call) => {
            if let Expression::StaticMemberExpression(member) = &call.callee {
                let is_jest_obj = matches!(&member.object,
                    Expression::Identifier(id) if id.name.as_str() == "jest"
                );

                if is_jest_obj {
                    let kind = match member.property.name.as_str() {
                        "mock" => Some(JestCallKind::Mock),
                        "doMock" => Some(JestCallKind::DoMock),
                        "unmock" => Some(JestCallKind::Unmock),
                        "dontMock" => Some(JestCallKind::DontMock),
                        "requireActual" => Some(JestCallKind::RequireActual),
                        _ => None,
                    };

                    if let Some(kind) = kind {
                        if let Some(Argument::StringLiteral(lit)) = call.arguments.first() {
                            out.push(JestCallRecord {
                                kind,
                                specifier: ModuleSpecifier::new(
                                    interner.intern(lit.value.as_str()),
                                ),
                                span: Span {
                                    start: call.span.start,
                                    end: call.span.end,
                                },
                            });
                        }
                        // For mock/doMock, still recurse into the factory argument
                        // (2nd arg) to find requireActual calls inside it.
                        if matches!(kind, JestCallKind::Mock | JestCallKind::DoMock) {
                            for arg in call.arguments.iter().skip(1) {
                                collect_jest_calls_arg(arg, interner, out);
                            }
                        }
                        return;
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
    out: &mut Vec<JestCallRecord>,
) {
    if let Some(expr) = arg.as_expression() {
        collect_jest_calls_expr(expr, interner, out);
    }
}
