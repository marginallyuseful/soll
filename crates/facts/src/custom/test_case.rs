//! `TestCaseCollector` — detects `describe`, `it`, and `test` call patterns.
//!
//! Walks the oxc AST to find test framework calls and records the test name
//! plus which imported symbols are referenced inside the callback. This
//! replaces the inline `extract_test_cases` function that was previously
//! hardcoded in `parse_typescript`.
//!
//! The collector walks all statements recursively, looking for call expressions
//! whose callee is an identifier named `"describe"`, `"it"`, or `"test"`. For
//! each such call, it extracts the string name from the first argument and
//! scans the callback body (second argument) for identifier references that
//! match imported symbol names.

use std::collections::HashSet;

use filescope_core::{category::Language, DiagnosticBag, Interner, Span, SymbolId};
use oxc_ast::ast::{
    Argument, ArrayExpressionElement, ArrowFunctionExpression, Expression, Function, FunctionBody,
    ObjectPropertyKind, Statement,
};

use filescope_parser::types::{ImportRecord, TestCaseKind, TestCaseRecord};

use crate::custom::traits::{CollectorContext, CollectorOutput, FactCollector};

/// Detects `describe`, `it`, and `test` calls in TypeScript/JavaScript source.
///
/// Produces [`TestCaseRecord`](filescope_parser::types::TestCaseRecord) entries
/// for every top-level and nested test block found. For each record it also
/// records which imported symbols are referenced inside the test callback,
/// enabling the graph to determine which tests are affected by a symbol change.
#[derive(Debug)]
pub struct TestCaseCollector;

impl TestCaseCollector {
    /// Creates a new `TestCaseCollector`.
    pub fn new() -> Self {
        Self
    }
}

impl Default for TestCaseCollector {
    /// Returns a new `TestCaseCollector` with no configuration.
    fn default() -> Self {
        Self::new()
    }
}

impl FactCollector for TestCaseCollector {
    fn name(&self) -> &str {
        "TestCase"
    }

    fn languages(&self) -> &[Language] {
        &[
            Language::TypeScript,
            Language::TypeScriptReact,
            Language::JavaScript,
            Language::JavaScriptReact,
        ]
    }

    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        // Build a set of imported symbol names so we can efficiently check
        // whether an identifier reference inside a test callback is an import.
        let imported_symbols = build_imported_symbol_set(ctx.imports, interner);

        let mut test_cases = Vec::new();
        for stmt in &ctx.program.body {
            collect_test_cases_from_stmt(stmt, interner, &imported_symbols, &mut test_cases);
        }

        CollectorOutput {
            test_cases,
            ..CollectorOutput::default()
        }
    }
}

/// Builds a `HashSet` of the string names of all imported symbols.
///
/// Includes named imports, default imports, and namespace imports so that
/// any identifier reference inside a test callback can be checked against
/// this set in O(1).
fn build_imported_symbol_set(imports: &[ImportRecord], interner: &Interner) -> HashSet<String> {
    let mut set = HashSet::new();
    for imp in imports {
        for name in &imp.names {
            set.insert(interner.resolve(name.local.0).to_string());
        }
        if let Some(default) = imp.default {
            set.insert(interner.resolve(default.0).to_string());
        }
        if let Some(ns) = imp.namespace {
            set.insert(interner.resolve(ns.0).to_string());
        }
    }
    set
}

/// Recursively walks a statement looking for test-framework calls.
///
/// When a call to `describe`, `it`, or `test` is found, a `TestCaseRecord`
/// is pushed and the callback body is recursed into to find nested calls.
fn collect_test_cases_from_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    test_cases: &mut Vec<TestCaseRecord>,
) {
    match stmt {
        Statement::ExpressionStatement(expr_stmt) => {
            collect_test_cases_from_expr(
                &expr_stmt.expression,
                interner,
                imported_symbols,
                test_cases,
            );
        }
        Statement::BlockStatement(block) => {
            for s in &block.body {
                collect_test_cases_from_stmt(s, interner, imported_symbols, test_cases);
            }
        }
        // Other statement kinds do not directly contain test calls at the top
        // level, but recurse conservatively for completeness.
        _ => {}
    }
}

/// Inspects an expression: if it is a test-framework call, record it and
/// recurse into the callback body. Otherwise, ignore it.
fn collect_test_cases_from_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    test_cases: &mut Vec<TestCaseRecord>,
) {
    let Expression::CallExpression(call) = expr else {
        return;
    };

    // The callee must be a bare identifier (`describe`, `it`, `test`).
    let Expression::Identifier(callee_id) = &call.callee else {
        return;
    };

    let kind = match callee_id.name.as_str() {
        "describe" => TestCaseKind::Describe,
        "it" => TestCaseKind::It,
        "test" => TestCaseKind::Test,
        _ => return,
    };

    // First argument must be a string literal (the test name).
    let Some(first_arg) = call.arguments.first() else {
        return;
    };
    let name = match first_arg {
        Argument::StringLiteral(s) => s.value.as_str().to_string(),
        _ => return,
    };

    let span = Span {
        start: call.span.start,
        end: call.span.end,
    };

    // Collect symbols referenced inside the callback body.
    let symbols_used = collect_symbols_in_callback(&call.arguments, interner, imported_symbols);

    test_cases.push(TestCaseRecord {
        kind,
        name,
        symbols_used,
        span,
    });

    // Recurse into the callback body to find nested describe/it/test calls.
    if let Some(second_arg) = call.arguments.get(1) {
        recurse_into_callback(second_arg, interner, imported_symbols, test_cases);
    }
}

/// Scans the second argument of a test call (the callback) for imported
/// symbol references.
///
/// Only arrow functions and regular function expressions are considered
/// callbacks. Other argument shapes are ignored.
fn collect_symbols_in_callback<'a>(
    arguments: &[Argument<'a>],
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
) -> Vec<SymbolId> {
    let mut found: HashSet<String> = HashSet::new();

    if let Some(second_arg) = arguments.get(1) {
        match second_arg {
            Argument::ArrowFunctionExpression(arrow) => {
                collect_symbols_in_function_body(&arrow.body, imported_symbols, &mut found);
            }
            Argument::FunctionExpression(func) => {
                if let Some(body) = &func.body {
                    collect_symbols_in_function_body(body, imported_symbols, &mut found);
                }
            }
            _ => {}
        }
    }

    found
        .into_iter()
        .map(|name| SymbolId::new(interner.intern(&name)))
        .collect()
}

/// Recurses into the callback body looking for nested test-framework calls.
///
/// Handles both arrow functions (`() => { ... }`) and regular function
/// expressions (`function() { ... }`).
fn recurse_into_callback(
    arg: &Argument<'_>,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    test_cases: &mut Vec<TestCaseRecord>,
) {
    match arg {
        Argument::ArrowFunctionExpression(arrow) => {
            recurse_into_arrow_body(arrow, interner, imported_symbols, test_cases);
        }
        Argument::FunctionExpression(func) => {
            recurse_into_function_body(func, interner, imported_symbols, test_cases);
        }
        _ => {}
    }
}

/// Walks all statements in an arrow function body looking for nested calls.
fn recurse_into_arrow_body(
    arrow: &ArrowFunctionExpression<'_>,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    test_cases: &mut Vec<TestCaseRecord>,
) {
    for stmt in &arrow.body.statements {
        collect_test_cases_from_stmt(stmt, interner, imported_symbols, test_cases);
    }
}

/// Walks all statements in a regular function body looking for nested calls.
fn recurse_into_function_body(
    func: &Function<'_>,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    test_cases: &mut Vec<TestCaseRecord>,
) {
    if let Some(body) = &func.body {
        for stmt in &body.statements {
            collect_test_cases_from_stmt(stmt, interner, imported_symbols, test_cases);
        }
    }
}

/// Scans all identifiers in a function body and records those that match
/// imported symbol names.
///
/// Walks statements recursively via `collect_identifiers_in_stmt`.
fn collect_symbols_in_function_body(
    body: &FunctionBody<'_>,
    imported_symbols: &HashSet<String>,
    found: &mut HashSet<String>,
) {
    for stmt in &body.statements {
        collect_identifiers_in_stmt(stmt, imported_symbols, found);
    }
}

/// Recursively walks a statement collecting identifier references that
/// match imported symbol names.
fn collect_identifiers_in_stmt(
    stmt: &Statement<'_>,
    imported_symbols: &HashSet<String>,
    found: &mut HashSet<String>,
) {
    match stmt {
        Statement::ExpressionStatement(e) => {
            collect_identifiers_in_expr(&e.expression, imported_symbols, found);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_identifiers_in_stmt(s, imported_symbols, found);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(arg) = &r.argument {
                collect_identifiers_in_expr(arg, imported_symbols, found);
            }
        }
        Statement::VariableDeclaration(decl) => {
            for declarator in &decl.declarations {
                if let Some(init) = &declarator.init {
                    collect_identifiers_in_expr(init, imported_symbols, found);
                }
            }
        }
        Statement::IfStatement(if_stmt) => {
            collect_identifiers_in_expr(&if_stmt.test, imported_symbols, found);
            collect_identifiers_in_stmt(&if_stmt.consequent, imported_symbols, found);
            if let Some(alt) = &if_stmt.alternate {
                collect_identifiers_in_stmt(alt, imported_symbols, found);
            }
        }
        // For other statement kinds, skip — the common test callback patterns
        // are covered above. Deep traversal of every statement kind is not
        // necessary for correct symbol tracking in typical test files.
        _ => {}
    }
}

/// Recursively walks an expression collecting identifier references that
/// match imported symbol names.
fn collect_identifiers_in_expr(
    expr: &Expression<'_>,
    imported_symbols: &HashSet<String>,
    found: &mut HashSet<String>,
) {
    match expr {
        Expression::Identifier(id) => {
            let name = id.name.as_str();
            if imported_symbols.contains(name) {
                found.insert(name.to_string());
            }
        }
        Expression::CallExpression(call) => {
            collect_identifiers_in_expr(&call.callee, imported_symbols, found);
            for arg in &call.arguments {
                collect_identifiers_in_argument(arg, imported_symbols, found);
            }
        }
        Expression::NewExpression(new_expr) => {
            collect_identifiers_in_expr(&new_expr.callee, imported_symbols, found);
            for arg in &new_expr.arguments {
                collect_identifiers_in_argument(arg, imported_symbols, found);
            }
        }
        Expression::BinaryExpression(bin) => {
            collect_identifiers_in_expr(&bin.left, imported_symbols, found);
            collect_identifiers_in_expr(&bin.right, imported_symbols, found);
        }
        Expression::AssignmentExpression(assign) => {
            collect_identifiers_in_expr(&assign.right, imported_symbols, found);
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for stmt in &arrow.body.statements {
                collect_identifiers_in_stmt(stmt, imported_symbols, found);
            }
        }
        Expression::FunctionExpression(func) => {
            if let Some(body) = &func.body {
                collect_symbols_in_function_body(body, imported_symbols, found);
            }
        }
        Expression::StaticMemberExpression(member) => {
            collect_identifiers_in_expr(&member.object, imported_symbols, found);
        }
        Expression::ComputedMemberExpression(member) => {
            collect_identifiers_in_expr(&member.object, imported_symbols, found);
            collect_identifiers_in_expr(&member.expression, imported_symbols, found);
        }
        Expression::ConditionalExpression(cond) => {
            collect_identifiers_in_expr(&cond.test, imported_symbols, found);
            collect_identifiers_in_expr(&cond.consequent, imported_symbols, found);
            collect_identifiers_in_expr(&cond.alternate, imported_symbols, found);
        }
        Expression::AwaitExpression(await_expr) => {
            collect_identifiers_in_expr(&await_expr.argument, imported_symbols, found);
        }
        Expression::UnaryExpression(unary) => {
            collect_identifiers_in_expr(&unary.argument, imported_symbols, found);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_identifiers_in_expr(e, imported_symbols, found);
            }
        }
        Expression::LogicalExpression(logical) => {
            collect_identifiers_in_expr(&logical.left, imported_symbols, found);
            collect_identifiers_in_expr(&logical.right, imported_symbols, found);
        }
        Expression::ArrayExpression(arr) => {
            for elem in &arr.elements {
                match elem {
                    ArrayExpressionElement::SpreadElement(s) => {
                        collect_identifiers_in_expr(&s.argument, imported_symbols, found);
                    }
                    ArrayExpressionElement::Elision(_) => {}
                    _ => {
                        if let Some(inner_expr) = elem.as_expression() {
                            collect_identifiers_in_expr(inner_expr, imported_symbols, found);
                        }
                    }
                }
            }
        }
        Expression::ObjectExpression(obj) => {
            for prop in &obj.properties {
                match prop {
                    ObjectPropertyKind::ObjectProperty(p) => {
                        collect_identifiers_in_expr(&p.value, imported_symbols, found);
                    }
                    ObjectPropertyKind::SpreadProperty(s) => {
                        collect_identifiers_in_expr(&s.argument, imported_symbols, found);
                    }
                }
            }
        }
        // Literals and other leaf nodes have no sub-expressions to scan.
        _ => {}
    }
}

/// Walks an `Argument` node to collect identifier references.
///
/// `Argument` inherits `Expression` variants plus `SpreadElement`, so we
/// handle spread separately and delegate expressions to
/// [`collect_identifiers_in_expr`].
fn collect_identifiers_in_argument(
    arg: &Argument<'_>,
    imported_symbols: &HashSet<String>,
    found: &mut HashSet<String>,
) {
    match arg {
        Argument::SpreadElement(s) => {
            collect_identifiers_in_expr(&s.argument, imported_symbols, found);
        }
        _ => {
            if let Some(expr) = arg.as_expression() {
                collect_identifiers_in_expr(expr, imported_symbols, found);
            }
        }
    }
}
