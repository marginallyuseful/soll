//! `DynamicRequireCollector` — detects `require('./path')` call patterns.
//!
//! Walks the oxc AST to find `require(specifier)` calls and records the
//! specifier as an additional dependency edge via `ImportAction::Add`. This
//! replaces the tree-sitter `DynamicRequire` built-in template.

use oxc_ast::ast::{
    Argument, Declaration, Expression, Statement, TSImportEqualsDeclaration, TSModuleReference,
};
use oxc_ast::ast::CallExpression;
use oxc_ast_visit::{walk, Visit};
use oxc_span::GetSpan;
use soll_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};

use crate::custom::non_literal::{literal_specifier, NonLiteralSpecifier, NON_LITERAL_REQUIRES};
use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// Detects `require('./path')` calls and produces dynamic dependency edges.
///
/// Any `require(specifier)` call with a string-literal specifier is
/// recorded as an `ImportRecord` with `is_dynamic = true` via `ImportAction::Add`
/// so the import graph treats the required module as a real dependency.
///
/// The collector walks the entire AST recursively because `require` calls
/// can appear anywhere: inside functions, conditionals, loops, or top-level.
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

    /// Walks the entire AST looking for `require(specifier)` calls.
    ///
    /// A `require` call whose first argument is a string literal gives an
    /// edge. Any other first argument, such as `require(someVar)`, is
    /// recorded under [`NON_LITERAL_REQUIRES`], which gives an
    /// unresolved-import diagnostic.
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
            collect_require_stmt(stmt, interner, &mut records);
        }
        let import_actions = records
            .into_iter()
            .map(|(specifier, span)| (specifier, ImportAction::Add { span }))
            .collect();
        let mut output = CollectorOutput {
            import_actions,
            ..Default::default()
        };
        let mut non_literal = NonLiteralRequires {
            source: ctx.source,
            sites: Vec::new(),
        };
        non_literal.visit_program(program);
        if !non_literal.sites.is_empty() {
            output
                .annotations
                .set(&NON_LITERAL_REQUIRES, &non_literal.sites);
        }
        output
    }
}

/// Recursively walks a [`Statement`] looking for `require(specifier)` calls.
fn collect_require_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    out: &mut Vec<(ModuleSpecifier, Span)>,
) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_require_expr(&s.expression, interner, out);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_require_stmt(s, interner, out);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                collect_require_expr(e, interner, out);
            }
        }
        Statement::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let Some(init) = &declarator.init {
                    collect_require_expr(init, interner, out);
                }
            }
        }
        Statement::FunctionDeclaration(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_require_stmt(s, interner, out);
                }
            }
        }
        Statement::IfStatement(i) => {
            collect_require_expr(&i.test, interner, out);
            collect_require_stmt(&i.consequent, interner, out);
            if let Some(alt) = &i.alternate {
                collect_require_stmt(alt, interner, out);
            }
        }
        Statement::ForStatement(f) => {
            collect_require_stmt(&f.body, interner, out);
        }
        Statement::ForInStatement(f) => {
            collect_require_expr(&f.right, interner, out);
            collect_require_stmt(&f.body, interner, out);
        }
        Statement::ForOfStatement(f) => {
            collect_require_expr(&f.right, interner, out);
            collect_require_stmt(&f.body, interner, out);
        }
        Statement::WhileStatement(w) => {
            collect_require_expr(&w.test, interner, out);
            collect_require_stmt(&w.body, interner, out);
        }
        Statement::DoWhileStatement(d) => {
            collect_require_stmt(&d.body, interner, out);
            collect_require_expr(&d.test, interner, out);
        }
        Statement::SwitchStatement(sw) => {
            collect_require_expr(&sw.discriminant, interner, out);
            for case in &sw.cases {
                if let Some(test) = &case.test {
                    collect_require_expr(test, interner, out);
                }
                for s in &case.consequent {
                    collect_require_stmt(s, interner, out);
                }
            }
        }
        Statement::ThrowStatement(t) => {
            collect_require_expr(&t.argument, interner, out);
        }
        Statement::LabeledStatement(l) => {
            collect_require_stmt(&l.body, interner, out);
        }
        Statement::TryStatement(t) => {
            for s in &t.block.body {
                collect_require_stmt(s, interner, out);
            }
            if let Some(handler) = &t.handler {
                for s in &handler.body.body {
                    collect_require_stmt(s, interner, out);
                }
            }
            if let Some(finalizer) = &t.finalizer {
                for s in &finalizer.body {
                    collect_require_stmt(s, interner, out);
                }
            }
        }
        Statement::ExportDefaultDeclaration(exp) => {
            if let Some(e) = exp.declaration.as_expression() {
                collect_require_expr(e, interner, out);
            }
        }
        Statement::ExportNamedDeclaration(exp) => match &exp.declaration {
            Some(Declaration::VariableDeclaration(v)) => {
                for declarator in &v.declarations {
                    if let Some(init) = &declarator.init {
                        collect_require_expr(init, interner, out);
                    }
                }
            }
            Some(Declaration::TSImportEqualsDeclaration(decl)) => {
                collect_import_equals(decl, interner, out);
            }
            _ => {}
        },
        Statement::TSImportEqualsDeclaration(decl) => {
            collect_import_equals(decl, interner, out);
        }
        _ => {}
    }
}

fn collect_import_equals(
    decl: &TSImportEqualsDeclaration<'_>,
    interner: &mut Interner,
    out: &mut Vec<(ModuleSpecifier, Span)>,
) {
    if let TSModuleReference::ExternalModuleReference(reference) = &decl.module_reference {
        out.push((
            ModuleSpecifier::new(interner.intern(reference.expression.value.as_str())),
            Span {
                start: reference.span.start,
                end: reference.span.end,
            },
        ));
    }
}

/// Recursively walks an [`Expression`] looking for `require(specifier)` calls.
///
/// When a `CallExpression` is found whose callee is the identifier `"require"`
/// and whose first argument is a string literal, an `ImportAction::Add` is
/// pushed to `out`. All other expression variants are recursed into so that
/// nested require calls (e.g. inside arrow functions or ternaries) are found.
fn collect_require_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    out: &mut Vec<(ModuleSpecifier, Span)>,
) {
    match expr {
        Expression::CallExpression(call) => {
            // Check whether the callee is the bare identifier `require`.
            if let Expression::Identifier(id) = &call.callee {
                if id.name.as_str() == "require" {
                    // Only capture the first argument when it is a string literal.
                    if let Some(Argument::StringLiteral(lit)) = call.arguments.first() {
                        out.push((
                            ModuleSpecifier::new(interner.intern(lit.value.as_str())),
                            Span {
                                start: call.span.start,
                                end: call.span.end,
                            },
                        ));
                        // Recurse remaining arguments in case they contain nested calls.
                        for arg in call.arguments.iter().skip(1) {
                            collect_require_arg(arg, interner, out);
                        }
                        return;
                    }
                }
            }
            // Not a require call (or argument was not a string literal) — recurse.
            collect_require_expr(&call.callee, interner, out);
            for arg in &call.arguments {
                collect_require_arg(arg, interner, out);
            }
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_require_stmt(s, interner, out);
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_require_stmt(s, interner, out);
                }
            }
        }
        Expression::AwaitExpression(aw) => {
            collect_require_expr(&aw.argument, interner, out);
        }
        Expression::ConditionalExpression(cond) => {
            collect_require_expr(&cond.test, interner, out);
            collect_require_expr(&cond.consequent, interner, out);
            collect_require_expr(&cond.alternate, interner, out);
        }
        Expression::AssignmentExpression(assign) => {
            collect_require_expr(&assign.right, interner, out);
        }
        Expression::LogicalExpression(logic) => {
            collect_require_expr(&logic.left, interner, out);
            collect_require_expr(&logic.right, interner, out);
        }
        Expression::BinaryExpression(bin) => {
            collect_require_expr(&bin.left, interner, out);
            collect_require_expr(&bin.right, interner, out);
        }
        Expression::UnaryExpression(un) => {
            collect_require_expr(&un.argument, interner, out);
        }
        Expression::ParenthesizedExpression(paren) => {
            collect_require_expr(&paren.expression, interner, out);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_require_expr(e, interner, out);
            }
        }
        Expression::NewExpression(new_expr) => {
            collect_require_expr(&new_expr.callee, interner, out);
            for arg in &new_expr.arguments {
                collect_require_arg(arg, interner, out);
            }
        }
        Expression::ObjectExpression(obj) => {
            for prop in &obj.properties {
                if let oxc_ast::ast::ObjectPropertyKind::ObjectProperty(p) = prop {
                    collect_require_expr(&p.value, interner, out);
                }
            }
        }
        Expression::ArrayExpression(arr) => {
            for elem in &arr.elements {
                if let oxc_ast::ast::ArrayExpressionElement::SpreadElement(s) = elem {
                    collect_require_expr(&s.argument, interner, out);
                } else if let Some(e) = elem.as_expression() {
                    collect_require_expr(e, interner, out);
                }
            }
        }
        Expression::TSAsExpression(ts) => {
            collect_require_expr(&ts.expression, interner, out);
        }
        Expression::TSSatisfiesExpression(ts) => {
            collect_require_expr(&ts.expression, interner, out);
        }
        Expression::TSNonNullExpression(ts) => {
            collect_require_expr(&ts.expression, interner, out);
        }
        Expression::TSTypeAssertion(ts) => {
            collect_require_expr(&ts.expression, interner, out);
        }
        _ => {}
    }
}

/// Walks an [`Argument`] looking for nested `require()` calls.
///
/// Handles `ArrowFunctionExpression` and `FunctionExpression` arguments because
/// `require` can appear inside callback bodies passed to other functions.
fn collect_require_arg(
    arg: &Argument<'_>,
    interner: &mut Interner,
    out: &mut Vec<(ModuleSpecifier, Span)>,
) {
    match arg {
        Argument::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_require_stmt(s, interner, out);
            }
        }
        Argument::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_require_stmt(s, interner, out);
                }
            }
        }
        _ => {
            if let Some(expr) = arg.as_expression() {
                collect_require_expr(expr, interner, out);
            }
        }
    }
}

struct NonLiteralRequires<'s> {
    source: &'s str,
    sites: Vec<NonLiteralSpecifier>,
}

impl<'a> Visit<'a> for NonLiteralRequires<'_> {
    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        let is_require =
            matches!(&call.callee, Expression::Identifier(id) if id.name.as_str() == "require");
        let argument = call.arguments.first().and_then(Argument::as_expression);
        if let (true, Some(argument)) = (is_require, argument) {
            if literal_specifier(argument).is_none() {
                self.sites.push(NonLiteralSpecifier::at(
                    self.source,
                    Span {
                        start: call.span.start,
                        end: call.span.end,
                    },
                    "require",
                    argument.span(),
                ));
            }
        }
        walk::walk_call_expression(self, call);
    }
}
