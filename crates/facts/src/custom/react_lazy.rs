//! `ReactLazyCollector` — detects `import()` expression patterns.
//!
//! Walks the oxc AST to find dynamic `import(specifier)` expressions and
//! records the specifier as an additional dependency edge (`DynamicImportRecord`).
//! This replaces the tree-sitter `ReactLazy` built-in template. Unlike the
//! tree-sitter version which needed pattern matching on `call_expression` with
//! an `import` function, oxc exposes a dedicated `ImportExpression` node.

use filescope_core::{category::Language, DiagnosticBag, Interner, ModuleSpecifier, Span};
use oxc_ast::ast::{Argument, Expression, Statement};

use crate::custom::traits::{
    AstContext, AstRequirement, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};

/// Detects dynamic `import()` expressions and produces dependency edges.
///
/// Any `import(specifier)` expression with a string-literal specifier is
/// recorded as a [`DynamicImportRecord`](filescope_parser::types::DynamicImportRecord).
/// This collector handles both bare `import('./module')` calls and
/// `React.lazy(() => import('./Component'))` patterns.
///
/// The collector walks the entire AST recursively because `import()` expressions
/// can appear anywhere: inside lazy wrappers, conditional expressions, or
/// module-level async initializers.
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

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::FullAst
    }

    /// Walks the entire AST looking for `import(specifier)` expressions.
    ///
    /// Only `import()` expressions whose source is a string literal are
    /// captured; dynamic expressions such as `import(someVar)` are ignored
    /// because they cannot be statically resolved.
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
            collect_dynamic_import_stmt(stmt, interner, &mut records);
        }
        let import_actions = records
            .into_iter()
            .map(|(specifier, span)| (specifier, ImportAction::Add { span }))
            .collect();
        CollectorOutput {
            import_actions,
            ..Default::default()
        }
    }
}

/// Recursively walks a [`Statement`] looking for `import(specifier)` expressions.
fn collect_dynamic_import_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    out: &mut Vec<(ModuleSpecifier, Span)>,
) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_dynamic_import_expr(&s.expression, interner, out);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_dynamic_import_stmt(s, interner, out);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                collect_dynamic_import_expr(e, interner, out);
            }
        }
        Statement::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let Some(init) = &declarator.init {
                    collect_dynamic_import_expr(init, interner, out);
                }
            }
        }
        Statement::FunctionDeclaration(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_dynamic_import_stmt(s, interner, out);
                }
            }
        }
        Statement::IfStatement(i) => {
            collect_dynamic_import_expr(&i.test, interner, out);
            collect_dynamic_import_stmt(&i.consequent, interner, out);
            if let Some(alt) = &i.alternate {
                collect_dynamic_import_stmt(alt, interner, out);
            }
        }
        Statement::ForStatement(f) => {
            collect_dynamic_import_stmt(&f.body, interner, out);
        }
        Statement::ForInStatement(f) => {
            collect_dynamic_import_expr(&f.right, interner, out);
            collect_dynamic_import_stmt(&f.body, interner, out);
        }
        Statement::ForOfStatement(f) => {
            collect_dynamic_import_expr(&f.right, interner, out);
            collect_dynamic_import_stmt(&f.body, interner, out);
        }
        Statement::WhileStatement(w) => {
            collect_dynamic_import_expr(&w.test, interner, out);
            collect_dynamic_import_stmt(&w.body, interner, out);
        }
        Statement::DoWhileStatement(d) => {
            collect_dynamic_import_stmt(&d.body, interner, out);
            collect_dynamic_import_expr(&d.test, interner, out);
        }
        Statement::SwitchStatement(sw) => {
            collect_dynamic_import_expr(&sw.discriminant, interner, out);
            for case in &sw.cases {
                if let Some(test) = &case.test {
                    collect_dynamic_import_expr(test, interner, out);
                }
                for s in &case.consequent {
                    collect_dynamic_import_stmt(s, interner, out);
                }
            }
        }
        Statement::ThrowStatement(t) => {
            collect_dynamic_import_expr(&t.argument, interner, out);
        }
        Statement::LabeledStatement(l) => {
            collect_dynamic_import_stmt(&l.body, interner, out);
        }
        Statement::TryStatement(t) => {
            for s in &t.block.body {
                collect_dynamic_import_stmt(s, interner, out);
            }
            if let Some(handler) = &t.handler {
                for s in &handler.body.body {
                    collect_dynamic_import_stmt(s, interner, out);
                }
            }
            if let Some(finalizer) = &t.finalizer {
                for s in &finalizer.body {
                    collect_dynamic_import_stmt(s, interner, out);
                }
            }
        }
        Statement::ExportDefaultDeclaration(exp) => {
            if let Some(e) = exp.declaration.as_expression() {
                collect_dynamic_import_expr(e, interner, out);
            }
        }
        Statement::ExportNamedDeclaration(exp) => {
            if let Some(oxc_ast::ast::Declaration::VariableDeclaration(v)) = &exp.declaration {
                for declarator in &v.declarations {
                    if let Some(init) = &declarator.init {
                        collect_dynamic_import_expr(init, interner, out);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Recursively walks an [`Expression`] looking for `import(specifier)` expressions.
///
/// When an `ImportExpression` is found whose source is a string literal, a
/// `DynamicImportRecord` is pushed to `out`. All other expression variants are
/// recursed into so that nested `import()` calls (e.g. inside arrow functions
/// or ternaries) are also found.
fn collect_dynamic_import_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    out: &mut Vec<(ModuleSpecifier, Span)>,
) {
    match expr {
        Expression::ImportExpression(import_expr) => {
            // Only capture string-literal specifiers; computed specifiers are skipped.
            if let Expression::StringLiteral(lit) = &import_expr.source {
                out.push((
                    ModuleSpecifier::new(interner.intern(lit.value.as_str())),
                    Span {
                        start: import_expr.span.start,
                        end: import_expr.span.end,
                    },
                ));
            }
        }
        Expression::CallExpression(call) => {
            collect_dynamic_import_expr(&call.callee, interner, out);
            for arg in &call.arguments {
                collect_dynamic_import_arg(arg, interner, out);
            }
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_dynamic_import_stmt(s, interner, out);
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_dynamic_import_stmt(s, interner, out);
                }
            }
        }
        Expression::AwaitExpression(aw) => {
            collect_dynamic_import_expr(&aw.argument, interner, out);
        }
        Expression::ConditionalExpression(cond) => {
            collect_dynamic_import_expr(&cond.test, interner, out);
            collect_dynamic_import_expr(&cond.consequent, interner, out);
            collect_dynamic_import_expr(&cond.alternate, interner, out);
        }
        Expression::AssignmentExpression(assign) => {
            collect_dynamic_import_expr(&assign.right, interner, out);
        }
        Expression::LogicalExpression(logic) => {
            collect_dynamic_import_expr(&logic.left, interner, out);
            collect_dynamic_import_expr(&logic.right, interner, out);
        }
        Expression::BinaryExpression(bin) => {
            collect_dynamic_import_expr(&bin.left, interner, out);
            collect_dynamic_import_expr(&bin.right, interner, out);
        }
        Expression::UnaryExpression(un) => {
            collect_dynamic_import_expr(&un.argument, interner, out);
        }
        Expression::ParenthesizedExpression(paren) => {
            collect_dynamic_import_expr(&paren.expression, interner, out);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_dynamic_import_expr(e, interner, out);
            }
        }
        Expression::NewExpression(new_expr) => {
            collect_dynamic_import_expr(&new_expr.callee, interner, out);
            for arg in &new_expr.arguments {
                collect_dynamic_import_arg(arg, interner, out);
            }
        }
        Expression::ObjectExpression(obj) => {
            for prop in &obj.properties {
                if let oxc_ast::ast::ObjectPropertyKind::ObjectProperty(p) = prop {
                    collect_dynamic_import_expr(&p.value, interner, out);
                }
            }
        }
        Expression::ArrayExpression(arr) => {
            for elem in &arr.elements {
                if let oxc_ast::ast::ArrayExpressionElement::SpreadElement(s) = elem {
                    collect_dynamic_import_expr(&s.argument, interner, out);
                } else if let Some(e) = elem.as_expression() {
                    collect_dynamic_import_expr(e, interner, out);
                }
            }
        }
        Expression::TSAsExpression(ts) => {
            collect_dynamic_import_expr(&ts.expression, interner, out);
        }
        Expression::TSSatisfiesExpression(ts) => {
            collect_dynamic_import_expr(&ts.expression, interner, out);
        }
        Expression::TSNonNullExpression(ts) => {
            collect_dynamic_import_expr(&ts.expression, interner, out);
        }
        Expression::TSTypeAssertion(ts) => {
            collect_dynamic_import_expr(&ts.expression, interner, out);
        }
        _ => {}
    }
}

/// Walks an [`Argument`] looking for `import()` expressions.
///
/// Handles `ImportExpression`, `ArrowFunctionExpression`, and `FunctionExpression`
/// argument variants because `import()` often appears inside callbacks passed to
/// `React.lazy(() => import('./Component'))` and similar wrappers.
fn collect_dynamic_import_arg(
    arg: &Argument<'_>,
    interner: &mut Interner,
    out: &mut Vec<(ModuleSpecifier, Span)>,
) {
    match arg {
        Argument::ImportExpression(import_expr) => {
            if let Expression::StringLiteral(lit) = &import_expr.source {
                out.push((
                    ModuleSpecifier::new(interner.intern(lit.value.as_str())),
                    Span {
                        start: import_expr.span.start,
                        end: import_expr.span.end,
                    },
                ));
            }
        }
        Argument::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_dynamic_import_stmt(s, interner, out);
            }
        }
        Argument::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_dynamic_import_stmt(s, interner, out);
                }
            }
        }
        _ => {
            if let Some(expr) = arg.as_expression() {
                collect_dynamic_import_expr(expr, interner, out);
            }
        }
    }
}
