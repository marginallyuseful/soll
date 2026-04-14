//! `VitestMockCollector` — detects Vitest mock/unmock/importActual/importMock patterns.
//!
//! Walks the oxc AST to find `vi.mock`, `vi.doMock`, `vi.unmock`,
//! `vi.doUnmock`, `vi.importActual`, and `vi.importMock` calls. Produces an
//! `import_actions` map that tells the pipeline which specifiers to sever
//! (mocked modules) and which to preserve as real dependencies
//! (`importActual` targets).

use std::collections::HashMap;

use oxc_ast::ast::{Argument, Expression, Statement};
use soll_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// Detects Vitest mock-related calls and produces import actions.
///
/// Walks the full AST to find all six Vitest mock APIs:
///
/// | Call | Effect |
/// |------|--------|
/// | `vi.mock(specifier)` | Severs the edge (Remove) |
/// | `vi.doMock(specifier)` | Severs the edge (Remove) |
/// | `vi.unmock(specifier)` | Cancels a prior mock |
/// | `vi.doUnmock(specifier)` | Cancels a prior doMock |
/// | `vi.importActual(specifier)` | Preserves the edge (Add), always wins |
/// | `vi.importMock(specifier)` | Adds a dependency edge (Add) |
///
/// The collector computes the net action per specifier internally:
/// `removed = (mocked ∪ doMocked) − unmocked − doUnmocked − importActual'd`
///
/// Only the final verdict is returned in `import_actions`. The reducer
/// gates these actions on vitest config presence — mock annotations from
/// this collector are ignored when no vitest config exists.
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

/// Internal classification of a detected Vitest call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VitestCallKind {
    /// `vi.mock(specifier)` — hoisted auto-mock.
    Mock,
    /// `vi.doMock(specifier)` — non-hoisted mock.
    DoMock,
    /// `vi.unmock(specifier)` — cancels a prior `mock` call.
    Unmock,
    /// `vi.doUnmock(specifier)` — cancels a prior `doMock` call.
    DoUnmock,
    /// `vi.importActual(specifier)` — import the real module, always wins.
    ImportActual,
    /// `vi.importMock(specifier)` — import the mocked version, adds edge.
    ImportMock,
}

/// A single detected Vitest mock-related call.
#[derive(Debug)]
struct VitestCallRecord {
    /// Which Vitest mock API was called.
    kind: VitestCallKind,
    /// The interned module specifier string.
    specifier: ModuleSpecifier,
    /// Source span of the full call expression.
    span: Span,
}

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

    /// Walks the AST, collects all Vitest mock-related calls, then resolves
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
            collect_vitest_calls_stmt(stmt, interner, &mut records);
        }

        let import_actions = resolve_actions(records);

        CollectorOutput {
            import_actions,
            ..Default::default()
        }
    }
}

/// Resolves a list of detected Vitest calls into a final `import_actions` map.
///
/// For each specifier, the resolution rules are:
/// 1. `importActual` always wins → `Add`
/// 2. `importMock` → `Add` (unless overridden by `importActual`)
/// 3. `unmock` / `doUnmock` cancels a prior `mock` / `doMock` → entry removed
/// 4. `mock` / `doMock` without cancellation → `Remove`
fn resolve_actions(records: Vec<VitestCallRecord>) -> HashMap<ModuleSpecifier, ImportAction> {
    /// Per-specifier state tracking which Vitest calls were seen.
    struct SpecifierState {
        /// Set when `vi.mock` or `vi.doMock` was called without cancellation.
        mocked: bool,
        /// Set when `vi.unmock` or `vi.doUnmock` was called.
        unmocked: bool,
        /// Set when `vi.importActual` was called — always wins.
        import_actual: bool,
        /// Set when `vi.importMock` was called — adds an edge.
        import_mock: bool,
        /// Span of the last relevant call (used for Add actions).
        last_span: Span,
    }

    let mut states: HashMap<ModuleSpecifier, SpecifierState> = HashMap::new();

    for record in records {
        let state = states.entry(record.specifier).or_insert(SpecifierState {
            mocked: false,
            unmocked: false,
            import_actual: false,
            import_mock: false,
            last_span: record.span,
        });
        state.last_span = record.span;

        match record.kind {
            VitestCallKind::Mock | VitestCallKind::DoMock => {
                state.mocked = true;
            }
            VitestCallKind::Unmock | VitestCallKind::DoUnmock => {
                state.unmocked = true;
            }
            VitestCallKind::ImportActual => {
                state.import_actual = true;
            }
            VitestCallKind::ImportMock => {
                state.import_mock = true;
            }
        }
    }

    let mut actions = HashMap::new();
    for (specifier, state) in states {
        if state.import_actual {
            // importActual always wins — preserve the dependency edge.
            actions.insert(
                specifier,
                ImportAction::Add {
                    span: state.last_span,
                },
            );
        } else if state.import_mock {
            // importMock — add a dependency on the mocked version.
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

/// Recursively walks a [`Statement`] to find Vitest mock-related calls.
fn collect_vitest_calls_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    out: &mut Vec<VitestCallRecord>,
) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_vitest_calls_expr(&s.expression, interner, out);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_vitest_calls_stmt(s, interner, out);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                collect_vitest_calls_expr(e, interner, out);
            }
        }
        Statement::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let Some(init) = &declarator.init {
                    collect_vitest_calls_expr(init, interner, out);
                }
            }
        }
        Statement::FunctionDeclaration(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_vitest_calls_stmt(s, interner, out);
                }
            }
        }
        Statement::IfStatement(i) => {
            collect_vitest_calls_expr(&i.test, interner, out);
            collect_vitest_calls_stmt(&i.consequent, interner, out);
            if let Some(alt) = &i.alternate {
                collect_vitest_calls_stmt(alt, interner, out);
            }
        }
        Statement::ForStatement(f) => {
            collect_vitest_calls_stmt(&f.body, interner, out);
        }
        Statement::ForInStatement(f) => {
            collect_vitest_calls_expr(&f.right, interner, out);
            collect_vitest_calls_stmt(&f.body, interner, out);
        }
        Statement::ForOfStatement(f) => {
            collect_vitest_calls_expr(&f.right, interner, out);
            collect_vitest_calls_stmt(&f.body, interner, out);
        }
        Statement::WhileStatement(w) => {
            collect_vitest_calls_expr(&w.test, interner, out);
            collect_vitest_calls_stmt(&w.body, interner, out);
        }
        Statement::DoWhileStatement(d) => {
            collect_vitest_calls_stmt(&d.body, interner, out);
            collect_vitest_calls_expr(&d.test, interner, out);
        }
        Statement::LabeledStatement(l) => {
            collect_vitest_calls_stmt(&l.body, interner, out);
        }
        Statement::TryStatement(t) => {
            for s in &t.block.body {
                collect_vitest_calls_stmt(s, interner, out);
            }
            if let Some(handler) = &t.handler {
                for s in &handler.body.body {
                    collect_vitest_calls_stmt(s, interner, out);
                }
            }
            if let Some(finalizer) = &t.finalizer {
                for s in &finalizer.body {
                    collect_vitest_calls_stmt(s, interner, out);
                }
            }
        }
        _ => {}
    }
}

/// Recursively walks an [`Expression`] to find Vitest mock-related calls.
///
/// Detects `vi.mock`, `vi.doMock`, `vi.unmock`, `vi.doUnmock`,
/// `vi.importActual`, and `vi.importMock` when called with a string-literal
/// first argument.
fn collect_vitest_calls_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    out: &mut Vec<VitestCallRecord>,
) {
    match expr {
        Expression::CallExpression(call) => {
            if let Expression::StaticMemberExpression(member) = &call.callee {
                let is_vi_obj = matches!(&member.object,
                    Expression::Identifier(id) if id.name.as_str() == "vi"
                );

                if is_vi_obj {
                    let kind = match member.property.name.as_str() {
                        "mock" => Some(VitestCallKind::Mock),
                        "doMock" => Some(VitestCallKind::DoMock),
                        "unmock" => Some(VitestCallKind::Unmock),
                        "doUnmock" => Some(VitestCallKind::DoUnmock),
                        "importActual" => Some(VitestCallKind::ImportActual),
                        "importMock" => Some(VitestCallKind::ImportMock),
                        _ => None,
                    };

                    if let Some(kind) = kind {
                        if let Some(Argument::StringLiteral(lit)) = call.arguments.first() {
                            out.push(VitestCallRecord {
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
                        // (2nd arg) to find importActual calls inside it.
                        if matches!(kind, VitestCallKind::Mock | VitestCallKind::DoMock) {
                            for arg in call.arguments.iter().skip(1) {
                                collect_vitest_calls_arg(arg, interner, out);
                            }
                        }
                        return;
                    }
                }
            }

            // Not a vi.* call — recurse into callee and args to find
            // vi calls inside callbacks (describe, it, beforeAll, etc.).
            collect_vitest_calls_expr(&call.callee, interner, out);
            for arg in &call.arguments {
                collect_vitest_calls_arg(arg, interner, out);
            }
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_vitest_calls_stmt(s, interner, out);
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_vitest_calls_stmt(s, interner, out);
                }
            }
        }
        Expression::AwaitExpression(aw) => {
            collect_vitest_calls_expr(&aw.argument, interner, out);
        }
        Expression::ConditionalExpression(cond) => {
            collect_vitest_calls_expr(&cond.test, interner, out);
            collect_vitest_calls_expr(&cond.consequent, interner, out);
            collect_vitest_calls_expr(&cond.alternate, interner, out);
        }
        Expression::AssignmentExpression(assign) => {
            collect_vitest_calls_expr(&assign.right, interner, out);
        }
        Expression::LogicalExpression(logic) => {
            collect_vitest_calls_expr(&logic.left, interner, out);
            collect_vitest_calls_expr(&logic.right, interner, out);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_vitest_calls_expr(e, interner, out);
            }
        }
        Expression::ParenthesizedExpression(paren) => {
            collect_vitest_calls_expr(&paren.expression, interner, out);
        }
        _ => {}
    }
}

/// Walks an [`Argument`] looking for Vitest mock-related calls.
fn collect_vitest_calls_arg(
    arg: &Argument<'_>,
    interner: &mut Interner,
    out: &mut Vec<VitestCallRecord>,
) {
    if let Some(expr) = arg.as_expression() {
        collect_vitest_calls_expr(expr, interner, out);
    }
}
