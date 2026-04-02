use std::collections::HashSet;

use filescope_core::{
    Diagnostic, DiagnosticBag, ErrorCode, FileId, Interner, LineColumn, ModuleSpecifier, Span,
    SymbolId,
};
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, BindingPattern, Declaration, ExportAllDeclaration, ExportDefaultDeclaration,
    ExportDefaultDeclarationKind, ExportNamedDeclaration, Expression, Function, ImportDeclaration,
    ImportDeclarationSpecifier, Statement,
};
use oxc_parser::Parser;
use oxc_span::SourceType;

use crate::types::{
    DynamicImportRecord, ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName,
    ParsedFile, TestCaseKind, TestCaseRecord,
};

/// Parses a TypeScript/TSX source string into a [`ParsedFile`].
///
/// Uses oxc_parser for fast, accurate parsing. Extracts static imports, exports,
/// dynamic `import()` calls, and test cases. Parse errors are pushed into
/// `diagnostics` rather than failing, so callers always receive a best-effort result.
///
/// When `is_tsx` is true, uses the TSX source type which supports JSX syntax;
/// when false, uses the plain TypeScript source type. Callers should derive
/// this flag from the file extension (`.tsx` vs `.ts`).
pub fn parse_typescript(
    source: &str,
    file_id: FileId,
    is_tsx: bool,
    interner: &mut Interner,
    diagnostics: &mut DiagnosticBag,
) -> ParsedFile {
    // The Allocator owns all arena-allocated AST nodes. It must outlive all references
    // to AST data — we extract everything we need (intern strings, copy spans) before
    // it is dropped at the end of this function.
    let allocator = Allocator::default();

    let source_type = if is_tsx {
        SourceType::tsx()
    } else {
        SourceType::ts()
    };

    let parser_return = Parser::new(&allocator, source, source_type).parse();

    // Map oxc parse errors to our Diagnostic type.
    // Extract the first label's byte offset to derive a 1-based line:column location.
    for error in parser_return.errors {
        let message = error.to_string();
        let location = error
            .labels
            .as_deref()
            .and_then(|labels| labels.first())
            .map(|label| offset_to_line_column(source, label.offset() as u32));
        let span = error
            .labels
            .as_deref()
            .and_then(|labels| labels.first())
            .map(|label| Span {
                start: label.offset() as u32,
                end: (label.offset() + label.len()) as u32,
            });

        let mut diag = Diagnostic::new(ErrorCode::ParseError, message);
        if let Some(loc) = location {
            diag = diag.with_location(loc);
        }
        if let Some(sp) = span {
            diag = diag.with_span(sp);
        }
        diagnostics.push(diag);
    }

    let program = parser_return.program;

    let mut imports = Vec::new();
    let mut exports = Vec::new();
    let mut dynamic_imports = Vec::new();

    for stmt in &program.body {
        match stmt {
            Statement::ImportDeclaration(decl) => {
                if let Some(record) = extract_import_declaration(decl, interner) {
                    imports.push(record);
                }
            }
            Statement::ExportNamedDeclaration(decl) => {
                if let Some(record) = extract_export_named(decl, interner) {
                    exports.push(record);
                }
            }
            Statement::ExportDefaultDeclaration(decl) => {
                if let Some(record) = extract_export_default(decl, interner) {
                    exports.push(record);
                }
            }
            Statement::ExportAllDeclaration(decl) => {
                if let Some(record) = extract_export_all(decl, interner) {
                    exports.push(record);
                }
            }
            _ => {}
        }

        // Scan every statement for dynamic import() calls.
        collect_dynamic_imports_stmt(stmt, interner, &mut dynamic_imports);
    }

    // Build the set of imported symbol names for test-case symbol tracking.
    let imported_symbols: HashSet<String> = imports
        .iter()
        .flat_map(|imp| {
            let mut syms = Vec::new();
            for name in &imp.names {
                syms.push(interner.resolve(name.local.0).to_string());
            }
            if let Some(default) = imp.default {
                syms.push(interner.resolve(default.0).to_string());
            }
            if let Some(ns) = imp.namespace {
                syms.push(interner.resolve(ns.0).to_string());
            }
            syms
        })
        .collect();

    let mut test_cases = Vec::new();
    for stmt in &program.body {
        collect_test_cases_stmt(stmt, interner, &imported_symbols, &mut test_cases);
    }

    ParsedFile {
        file_id,
        imports,
        exports,
        dynamic_imports,
        test_cases,
    }
}

// ── Import extraction ─────────────────────────────────────────────────────────

/// Extracts a single static import declaration into an [`ImportRecord`].
fn extract_import_declaration(
    decl: &ImportDeclaration<'_>,
    interner: &mut Interner,
) -> Option<ImportRecord> {
    use oxc_ast::ast::ImportOrExportKind;

    let specifier = ModuleSpecifier::new(interner.intern(decl.source.value.as_str()));
    let span = Span {
        start: decl.span.start,
        end: decl.span.end,
    };
    let is_type_only = decl.import_kind == ImportOrExportKind::Type;

    let mut names = Vec::new();
    let mut default = None;
    let mut namespace = None;
    let has_import_clause = decl.specifiers.as_ref().is_some_and(|s| !s.is_empty());

    if let Some(specifiers) = &decl.specifiers {
        for spec in specifiers {
            match spec {
                ImportDeclarationSpecifier::ImportSpecifier(s) => {
                    let local_name = s.local.name.as_str();
                    let imported_name = s.imported.name().as_str();
                    names.push(ImportedName {
                        local: SymbolId::new(interner.intern(local_name)),
                        imported: SymbolId::new(interner.intern(imported_name)),
                    });
                }
                ImportDeclarationSpecifier::ImportDefaultSpecifier(s) => {
                    default = Some(SymbolId::new(interner.intern(s.local.name.as_str())));
                }
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(s) => {
                    namespace = Some(SymbolId::new(interner.intern(s.local.name.as_str())));
                }
            }
        }
    }

    Some(ImportRecord {
        specifier,
        names,
        default,
        namespace,
        is_type_only,
        is_side_effect: !has_import_clause,
        span,
    })
}

// ── Export extraction ─────────────────────────────────────────────────────────

/// Extracts a named export declaration (`export { a, b }` or `export const x = …`).
fn extract_export_named(
    decl: &ExportNamedDeclaration<'_>,
    interner: &mut Interner,
) -> Option<ExportRecord> {
    use oxc_ast::ast::ImportOrExportKind;

    let span = Span {
        start: decl.span.start,
        end: decl.span.end,
    };
    let is_type_only = decl.export_kind == ImportOrExportKind::Type;

    // Re-export with a source: `export { a } from './mod'`
    if let Some(source) = &decl.source {
        let source_specifier = ModuleSpecifier::new(interner.intern(source.value.as_str()));
        let names: Vec<ExportedName> = decl
            .specifiers
            .iter()
            .map(|s| ExportedName {
                local: SymbolId::new(interner.intern(s.local.name().as_str())),
                exported: SymbolId::new(interner.intern(s.exported.name().as_str())),
            })
            .collect();
        return Some(ExportRecord {
            kind: ExportKind::ReExportNamed {
                source: source_specifier,
            },
            names,
            is_type_only,
            span,
        });
    }

    // Export clause: `export { a, b }`
    if !decl.specifiers.is_empty() {
        let names: Vec<ExportedName> = decl
            .specifiers
            .iter()
            .map(|s| ExportedName {
                local: SymbolId::new(interner.intern(s.local.name().as_str())),
                exported: SymbolId::new(interner.intern(s.exported.name().as_str())),
            })
            .collect();
        return Some(ExportRecord {
            kind: ExportKind::Named,
            names,
            is_type_only,
            span,
        });
    }

    // Inline export: `export const/function/class/interface/type/enum …`
    if let Some(declaration) = &decl.declaration {
        return extract_declaration_names(declaration, is_type_only, span, interner);
    }

    None
}

/// Extracts the exported name(s) from an inline declaration.
fn extract_declaration_names(
    decl: &Declaration<'_>,
    is_type_only: bool,
    span: Span,
    interner: &mut Interner,
) -> Option<ExportRecord> {
    match decl {
        Declaration::VariableDeclaration(v) => {
            let names: Vec<ExportedName> = v
                .declarations
                .iter()
                .filter_map(|declarator| {
                    if let BindingPattern::BindingIdentifier(id) = &declarator.id {
                        let sym = SymbolId::new(interner.intern(id.name.as_str()));
                        Some(ExportedName {
                            local: sym,
                            exported: sym,
                        })
                    } else {
                        None
                    }
                })
                .collect();
            if names.is_empty() {
                return None;
            }
            Some(ExportRecord {
                kind: ExportKind::Named,
                names,
                is_type_only,
                span,
            })
        }
        Declaration::FunctionDeclaration(f) => {
            let name = f.id.as_ref()?.name.as_str();
            let sym = SymbolId::new(interner.intern(name));
            Some(ExportRecord {
                kind: ExportKind::Named,
                names: vec![ExportedName {
                    local: sym,
                    exported: sym,
                }],
                is_type_only,
                span,
            })
        }
        Declaration::ClassDeclaration(c) => {
            let name = c.id.as_ref()?.name.as_str();
            let sym = SymbolId::new(interner.intern(name));
            Some(ExportRecord {
                kind: ExportKind::Named,
                names: vec![ExportedName {
                    local: sym,
                    exported: sym,
                }],
                is_type_only,
                span,
            })
        }
        Declaration::TSTypeAliasDeclaration(t) => {
            let sym = SymbolId::new(interner.intern(t.id.name.as_str()));
            Some(ExportRecord {
                kind: ExportKind::Named,
                names: vec![ExportedName {
                    local: sym,
                    exported: sym,
                }],
                is_type_only,
                span,
            })
        }
        Declaration::TSInterfaceDeclaration(t) => {
            let sym = SymbolId::new(interner.intern(t.id.name.as_str()));
            Some(ExportRecord {
                kind: ExportKind::Named,
                names: vec![ExportedName {
                    local: sym,
                    exported: sym,
                }],
                is_type_only,
                span,
            })
        }
        Declaration::TSEnumDeclaration(t) => {
            let sym = SymbolId::new(interner.intern(t.id.name.as_str()));
            Some(ExportRecord {
                kind: ExportKind::Named,
                names: vec![ExportedName {
                    local: sym,
                    exported: sym,
                }],
                is_type_only,
                span,
            })
        }
        _ => None,
    }
}

/// Extracts a default export declaration (`export default …`).
fn extract_export_default(
    decl: &ExportDefaultDeclaration<'_>,
    interner: &mut Interner,
) -> Option<ExportRecord> {
    let span = Span {
        start: decl.span.start,
        end: decl.span.end,
    };

    let names = match &decl.declaration {
        ExportDefaultDeclarationKind::FunctionDeclaration(f) => {
            extract_function_export_name(f, interner)
        }
        ExportDefaultDeclarationKind::ClassDeclaration(c) => {
            if let Some(id) = &c.id {
                let sym = SymbolId::new(interner.intern(id.name.as_str()));
                vec![ExportedName {
                    local: sym,
                    exported: SymbolId::new(interner.intern("default")),
                }]
            } else {
                vec![]
            }
        }
        _ => vec![],
    };

    Some(ExportRecord {
        kind: ExportKind::Default,
        names,
        is_type_only: false,
        span,
    })
}

/// Returns the exported names for a default function export, if it is named.
fn extract_function_export_name(func: &Function<'_>, interner: &mut Interner) -> Vec<ExportedName> {
    if let Some(id) = &func.id {
        let sym = SymbolId::new(interner.intern(id.name.as_str()));
        vec![ExportedName {
            local: sym,
            exported: SymbolId::new(interner.intern("default")),
        }]
    } else {
        vec![]
    }
}

/// Extracts a wildcard re-export (`export * from './mod'` or
/// `export * as Foo from './mod'`).
fn extract_export_all(
    decl: &ExportAllDeclaration<'_>,
    interner: &mut Interner,
) -> Option<ExportRecord> {
    use oxc_ast::ast::ImportOrExportKind;

    let span = Span {
        start: decl.span.start,
        end: decl.span.end,
    };
    let is_type_only = decl.export_kind == ImportOrExportKind::Type;
    let source_specifier = ModuleSpecifier::new(interner.intern(decl.source.value.as_str()));

    let kind = if let Some(exported) = &decl.exported {
        ExportKind::ReExportNamespace {
            source: source_specifier,
            namespace: SymbolId::new(interner.intern(exported.name().as_str())),
        }
    } else {
        ExportKind::ReExportWildcard {
            source: source_specifier,
        }
    };

    Some(ExportRecord {
        kind,
        names: vec![],
        is_type_only,
        span,
    })
}

// ── Dynamic import extraction ─────────────────────────────────────────────────

/// Recursively walks a [`Statement`] to collect all `import(…)` expressions
/// with string-literal arguments.
///
/// Dynamic imports can appear anywhere in the AST — inside function bodies,
/// arrow functions, conditional expressions, etc. — so full recursive descent
/// is required.
fn collect_dynamic_imports_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    out: &mut Vec<DynamicImportRecord>,
) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_dynamic_imports_expr(&s.expression, interner, out);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_dynamic_imports_stmt(s, interner, out);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                collect_dynamic_imports_expr(e, interner, out);
            }
        }
        Statement::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let Some(init) = &declarator.init {
                    collect_dynamic_imports_expr(init, interner, out);
                }
            }
        }
        Statement::FunctionDeclaration(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_dynamic_imports_stmt(s, interner, out);
                }
            }
        }
        Statement::IfStatement(i) => {
            collect_dynamic_imports_expr(&i.test, interner, out);
            collect_dynamic_imports_stmt(&i.consequent, interner, out);
            if let Some(alt) = &i.alternate {
                collect_dynamic_imports_stmt(alt, interner, out);
            }
        }
        Statement::ForStatement(f) => {
            collect_dynamic_imports_stmt(&f.body, interner, out);
        }
        Statement::ForInStatement(f) => {
            collect_dynamic_imports_expr(&f.right, interner, out);
            collect_dynamic_imports_stmt(&f.body, interner, out);
        }
        Statement::ForOfStatement(f) => {
            collect_dynamic_imports_expr(&f.right, interner, out);
            collect_dynamic_imports_stmt(&f.body, interner, out);
        }
        Statement::WhileStatement(w) => {
            collect_dynamic_imports_expr(&w.test, interner, out);
            collect_dynamic_imports_stmt(&w.body, interner, out);
        }
        Statement::DoWhileStatement(d) => {
            collect_dynamic_imports_stmt(&d.body, interner, out);
            collect_dynamic_imports_expr(&d.test, interner, out);
        }
        Statement::SwitchStatement(sw) => {
            collect_dynamic_imports_expr(&sw.discriminant, interner, out);
            for case in &sw.cases {
                if let Some(test) = &case.test {
                    collect_dynamic_imports_expr(test, interner, out);
                }
                for s in &case.consequent {
                    collect_dynamic_imports_stmt(s, interner, out);
                }
            }
        }
        Statement::ThrowStatement(t) => {
            collect_dynamic_imports_expr(&t.argument, interner, out);
        }
        Statement::LabeledStatement(l) => {
            collect_dynamic_imports_stmt(&l.body, interner, out);
        }
        Statement::TryStatement(t) => {
            for s in &t.block.body {
                collect_dynamic_imports_stmt(s, interner, out);
            }
            if let Some(handler) = &t.handler {
                for s in &handler.body.body {
                    collect_dynamic_imports_stmt(s, interner, out);
                }
            }
            if let Some(finalizer) = &t.finalizer {
                for s in &finalizer.body {
                    collect_dynamic_imports_stmt(s, interner, out);
                }
            }
        }
        Statement::ExportDefaultDeclaration(exp) => {
            if let Some(e) = exp.declaration.as_expression() {
                collect_dynamic_imports_expr(e, interner, out);
            }
        }
        Statement::ExportNamedDeclaration(exp) => {
            // Handle `export const x = import('./foo')` etc.
            if let Some(oxc_ast::ast::Declaration::VariableDeclaration(v)) = &exp.declaration {
                for declarator in &v.declarations {
                    if let Some(init) = &declarator.init {
                        collect_dynamic_imports_expr(init, interner, out);
                    }
                }
            }
        }
        _ => {}
    }
}

/// Recursively walks an [`Expression`] to collect `import(…)` calls.
fn collect_dynamic_imports_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    out: &mut Vec<DynamicImportRecord>,
) {
    match expr {
        Expression::ImportExpression(import_expr) => {
            // Only capture string-literal specifiers; computed specifiers are skipped.
            if let Expression::StringLiteral(lit) = &import_expr.source {
                out.push(DynamicImportRecord {
                    specifier: ModuleSpecifier::new(interner.intern(lit.value.as_str())),
                    span: Span {
                        start: import_expr.span.start,
                        end: import_expr.span.end,
                    },
                });
            }
        }
        Expression::CallExpression(call) => {
            collect_dynamic_imports_expr(&call.callee, interner, out);
            for arg in &call.arguments {
                collect_dynamic_imports_arg(arg, interner, out);
            }
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_dynamic_imports_stmt(s, interner, out);
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_dynamic_imports_stmt(s, interner, out);
                }
            }
        }
        Expression::AwaitExpression(aw) => {
            collect_dynamic_imports_expr(&aw.argument, interner, out);
        }
        Expression::ConditionalExpression(cond) => {
            collect_dynamic_imports_expr(&cond.test, interner, out);
            collect_dynamic_imports_expr(&cond.consequent, interner, out);
            collect_dynamic_imports_expr(&cond.alternate, interner, out);
        }
        Expression::AssignmentExpression(assign) => {
            collect_dynamic_imports_expr(&assign.right, interner, out);
        }
        Expression::LogicalExpression(logic) => {
            collect_dynamic_imports_expr(&logic.left, interner, out);
            collect_dynamic_imports_expr(&logic.right, interner, out);
        }
        Expression::BinaryExpression(bin) => {
            collect_dynamic_imports_expr(&bin.left, interner, out);
            collect_dynamic_imports_expr(&bin.right, interner, out);
        }
        Expression::UnaryExpression(un) => {
            collect_dynamic_imports_expr(&un.argument, interner, out);
        }
        Expression::ParenthesizedExpression(paren) => {
            collect_dynamic_imports_expr(&paren.expression, interner, out);
        }
        Expression::SequenceExpression(seq) => {
            for e in &seq.expressions {
                collect_dynamic_imports_expr(e, interner, out);
            }
        }
        Expression::NewExpression(new_expr) => {
            collect_dynamic_imports_expr(&new_expr.callee, interner, out);
            for arg in &new_expr.arguments {
                collect_dynamic_imports_arg(arg, interner, out);
            }
        }
        Expression::ObjectExpression(obj) => {
            for prop in &obj.properties {
                if let oxc_ast::ast::ObjectPropertyKind::ObjectProperty(p) = prop {
                    collect_dynamic_imports_expr(&p.value, interner, out);
                }
            }
        }
        Expression::ArrayExpression(arr) => {
            for elem in &arr.elements {
                if let oxc_ast::ast::ArrayExpressionElement::SpreadElement(s) = elem {
                    collect_dynamic_imports_expr(&s.argument, interner, out);
                } else if let Some(expr) = elem.as_expression() {
                    collect_dynamic_imports_expr(expr, interner, out);
                }
            }
        }
        Expression::TemplateLiteral(tpl) => {
            for e in &tpl.expressions {
                collect_dynamic_imports_expr(e, interner, out);
            }
        }
        Expression::TaggedTemplateExpression(tagged) => {
            collect_dynamic_imports_expr(&tagged.tag, interner, out);
            for e in &tagged.quasi.expressions {
                collect_dynamic_imports_expr(e, interner, out);
            }
        }
        Expression::YieldExpression(y) => {
            if let Some(arg) = &y.argument {
                collect_dynamic_imports_expr(arg, interner, out);
            }
        }
        Expression::ClassExpression(cls) => {
            for item in &cls.body.body {
                if let oxc_ast::ast::ClassElement::MethodDefinition(m) = item {
                    if let Some(body) = &m.value.body {
                        for s in &body.statements {
                            collect_dynamic_imports_stmt(s, interner, out);
                        }
                    }
                }
            }
        }
        Expression::TSAsExpression(ts) => {
            collect_dynamic_imports_expr(&ts.expression, interner, out);
        }
        Expression::TSSatisfiesExpression(ts) => {
            collect_dynamic_imports_expr(&ts.expression, interner, out);
        }
        Expression::TSNonNullExpression(ts) => {
            collect_dynamic_imports_expr(&ts.expression, interner, out);
        }
        Expression::TSTypeAssertion(ts) => {
            collect_dynamic_imports_expr(&ts.expression, interner, out);
        }
        _ => {}
    }
}

/// Walks an [`Argument`] looking for dynamic `import()` calls.
fn collect_dynamic_imports_arg(
    arg: &Argument<'_>,
    interner: &mut Interner,
    out: &mut Vec<DynamicImportRecord>,
) {
    // Argument inherits all Expression variants, so we can destructure them directly.
    match arg {
        Argument::ImportExpression(import_expr) => {
            if let Expression::StringLiteral(lit) = &import_expr.source {
                out.push(DynamicImportRecord {
                    specifier: ModuleSpecifier::new(interner.intern(lit.value.as_str())),
                    span: Span {
                        start: import_expr.span.start,
                        end: import_expr.span.end,
                    },
                });
            }
        }
        Argument::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_dynamic_imports_stmt(s, interner, out);
            }
        }
        Argument::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_dynamic_imports_stmt(s, interner, out);
                }
            }
        }
        _ => {}
    }
}

// ── Test case extraction ──────────────────────────────────────────────────────

/// Recursively walks a [`Statement`] looking for `describe`, `it`, or `test`
/// call expressions.
fn collect_test_cases_stmt(
    stmt: &Statement<'_>,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    out: &mut Vec<TestCaseRecord>,
) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_test_cases_expr(&s.expression, interner, imported_symbols, out);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_test_cases_stmt(s, interner, imported_symbols, out);
            }
        }
        Statement::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let Some(init) = &declarator.init {
                    collect_test_cases_expr(init, interner, imported_symbols, out);
                }
            }
        }
        _ => {}
    }
}

/// Recursively walks an [`Expression`] looking for test framework calls.
///
/// When a matching `describe`, `it`, or `test` call is found, the record is pushed
/// and the callback body is also recursed to capture nested test cases.
fn collect_test_cases_expr(
    expr: &Expression<'_>,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    out: &mut Vec<TestCaseRecord>,
) {
    if let Expression::CallExpression(call) = expr {
        if let Some((kind, name)) = try_extract_test_call_kind_name(call) {
            let span = Span {
                start: call.span.start,
                end: call.span.end,
            };
            let symbols_used =
                collect_symbols_in_callback(&call.arguments, imported_symbols, interner);
            out.push(TestCaseRecord {
                kind,
                name,
                symbols_used,
                span,
            });

            // Recurse into the callback body for nested describe/it/test blocks.
            recurse_into_callback_for_tests(&call.arguments, interner, imported_symbols, out);
            return;
        }

        // Not a test call — walk arguments for any nested test calls.
        for arg in &call.arguments {
            collect_test_cases_arg(arg, interner, imported_symbols, out);
        }
    }
}

/// Checks whether a call expression is a Jest/Vitest test framework call.
///
/// Returns `(kind, name)` when the callee is a bare identifier in
/// `{"describe", "it", "test"}` and the first argument is a string literal.
fn try_extract_test_call_kind_name(
    call: &oxc_ast::ast::CallExpression<'_>,
) -> Option<(TestCaseKind, String)> {
    let kind = if let Expression::Identifier(id) = &call.callee {
        match id.name.as_str() {
            "describe" => TestCaseKind::Describe,
            "it" => TestCaseKind::It,
            "test" => TestCaseKind::Test,
            _ => return None,
        }
    } else {
        return None;
    };

    // First argument must be a string literal (the test name).
    let name = call.arguments.first().and_then(|arg| {
        if let Argument::StringLiteral(lit) = arg {
            Some(lit.value.as_str().to_string())
        } else {
            None
        }
    })?;

    Some((kind, name))
}

/// Collects all imported symbol identifiers referenced inside a test callback.
///
/// Scans the second argument of a test call (the callback body) for identifier
/// references that match a known imported symbol name.
fn collect_symbols_in_callback(
    arguments: &oxc_allocator::Vec<'_, Argument<'_>>,
    imported_symbols: &HashSet<String>,
    interner: &mut Interner,
) -> Vec<SymbolId> {
    let mut found: HashSet<String> = HashSet::new();

    // The callback is the second argument (index 1): `test('name', () => { … })`.
    if let Some(callback_arg) = arguments.get(1) {
        collect_identifiers_in_arg(callback_arg, imported_symbols, &mut found);
    }

    found
        .into_iter()
        .map(|name| SymbolId::new(interner.intern(&name)))
        .collect()
}

/// Recurses into the callback body of a test call to extract nested test cases.
fn recurse_into_callback_for_tests(
    arguments: &oxc_allocator::Vec<'_, Argument<'_>>,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    out: &mut Vec<TestCaseRecord>,
) {
    if let Some(callback_arg) = arguments.get(1) {
        match callback_arg {
            Argument::ArrowFunctionExpression(arrow) => {
                for s in &arrow.body.statements {
                    collect_test_cases_stmt(s, interner, imported_symbols, out);
                }
            }
            Argument::FunctionExpression(f) => {
                if let Some(body) = &f.body {
                    for s in &body.statements {
                        collect_test_cases_stmt(s, interner, imported_symbols, out);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Walks an [`Argument`] looking for nested test calls.
fn collect_test_cases_arg(
    arg: &Argument<'_>,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    out: &mut Vec<TestCaseRecord>,
) {
    match arg {
        Argument::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_test_cases_stmt(s, interner, imported_symbols, out);
            }
        }
        Argument::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_test_cases_stmt(s, interner, imported_symbols, out);
                }
            }
        }
        _ => {}
    }
}

// ── Symbol identifier collection ──────────────────────────────────────────────

/// Recursively collects identifier names from a callback argument that match
/// any of the imported symbol names.
fn collect_identifiers_in_arg(
    arg: &Argument<'_>,
    imported_symbols: &HashSet<String>,
    found: &mut HashSet<String>,
) {
    match arg {
        Argument::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_identifiers_in_stmt(s, imported_symbols, found);
            }
        }
        Argument::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_identifiers_in_stmt(s, imported_symbols, found);
                }
            }
        }
        _ => {}
    }
}

/// Recursively collects identifier references from a statement.
fn collect_identifiers_in_stmt(
    stmt: &Statement<'_>,
    imported_symbols: &HashSet<String>,
    found: &mut HashSet<String>,
) {
    match stmt {
        Statement::ExpressionStatement(s) => {
            collect_identifiers_in_expr(&s.expression, imported_symbols, found);
        }
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_identifiers_in_stmt(s, imported_symbols, found);
            }
        }
        Statement::ReturnStatement(r) => {
            if let Some(e) = &r.argument {
                collect_identifiers_in_expr(e, imported_symbols, found);
            }
        }
        Statement::VariableDeclaration(v) => {
            for declarator in &v.declarations {
                if let Some(init) = &declarator.init {
                    collect_identifiers_in_expr(init, imported_symbols, found);
                }
            }
        }
        _ => {}
    }
}

/// Recursively collects identifier references from an expression.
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
                collect_identifiers_in_arg_for_symbols(arg, imported_symbols, found);
            }
        }
        Expression::NewExpression(new_expr) => {
            collect_identifiers_in_expr(&new_expr.callee, imported_symbols, found);
            for arg in &new_expr.arguments {
                collect_identifiers_in_arg_for_symbols(arg, imported_symbols, found);
            }
        }
        Expression::StaticMemberExpression(member) => {
            collect_identifiers_in_expr(&member.object, imported_symbols, found);
        }
        Expression::ComputedMemberExpression(member) => {
            collect_identifiers_in_expr(&member.object, imported_symbols, found);
        }
        Expression::ArrowFunctionExpression(arrow) => {
            for s in &arrow.body.statements {
                collect_identifiers_in_stmt(s, imported_symbols, found);
            }
        }
        Expression::FunctionExpression(f) => {
            if let Some(body) = &f.body {
                for s in &body.statements {
                    collect_identifiers_in_stmt(s, imported_symbols, found);
                }
            }
        }
        _ => {}
    }
}

/// Recursively collects identifier references from a call argument.
fn collect_identifiers_in_arg_for_symbols(
    arg: &Argument<'_>,
    imported_symbols: &HashSet<String>,
    found: &mut HashSet<String>,
) {
    match arg {
        Argument::Identifier(id) => {
            let name = id.name.as_str();
            if imported_symbols.contains(name) {
                found.insert(name.to_string());
            }
        }
        Argument::CallExpression(call) => {
            collect_identifiers_in_expr(&call.callee, imported_symbols, found);
            for a in &call.arguments {
                collect_identifiers_in_arg_for_symbols(a, imported_symbols, found);
            }
        }
        Argument::NewExpression(new_expr) => {
            collect_identifiers_in_expr(&new_expr.callee, imported_symbols, found);
            for a in &new_expr.arguments {
                collect_identifiers_in_arg_for_symbols(a, imported_symbols, found);
            }
        }
        _ => {}
    }
}

// ── Offset-to-line-column helper ──────────────────────────────────────────────

/// Converts a byte offset into a 1-based [`LineColumn`] position.
///
/// Scans `source` up to `offset`, counting newlines to determine the line.
/// Used to annotate parse diagnostics with precise source locations.
#[allow(dead_code)]
fn offset_to_line_column(source: &str, offset: u32) -> LineColumn {
    let offset = offset as usize;
    let text = if offset <= source.len() {
        &source[..offset]
    } else {
        source
    };
    let line = text.bytes().filter(|&b| b == b'\n').count() as u32 + 1;
    let last_newline = text.rfind('\n').map_or(0, |pos| pos + 1);
    let column = (offset - last_newline) as u32 + 1;
    LineColumn { line, column }
}

#[cfg(test)]
mod tests {
    use filescope_core::{DiagnosticBag, FileId, InternId, Interner};

    use super::*;
    use crate::types::{ExportKind, TestCaseKind};

    fn file_id() -> FileId {
        FileId::new(InternId(0))
    }

    fn parse(src: &str) -> (ParsedFile, Interner) {
        let mut interner = Interner::new();
        let mut diags = DiagnosticBag::new();
        let file = parse_typescript(src, file_id(), false, &mut interner, &mut diags);
        (file, interner)
    }

    #[test]
    fn single_quoted_specifier_is_stripped() {
        let (file, interner) = parse("import './foo';");
        assert_eq!(interner.resolve(file.imports[0].specifier.0), "./foo");
    }

    #[test]
    fn double_quoted_specifier_is_stripped() {
        let (file, interner) = parse("import \"./bar\";");
        assert_eq!(interner.resolve(file.imports[0].specifier.0), "./bar");
    }

    #[test]
    fn import_type_sets_is_type_only() {
        let (file, _) = parse("import type { Foo } from './types';");
        assert!(file.imports[0].is_type_only);
    }

    #[test]
    fn regular_import_is_not_type_only() {
        let (file, _) = parse("import { Foo } from './types';");
        assert!(!file.imports[0].is_type_only);
    }

    #[test]
    fn aliased_import_captures_both_names() {
        let (file, interner) = parse("import { foo as bar } from './mod';");
        let names = &file.imports[0].names;
        assert_eq!(names.len(), 1);
        assert_eq!(interner.resolve(names[0].imported.0), "foo");
        assert_eq!(interner.resolve(names[0].local.0), "bar");
    }

    #[test]
    fn non_aliased_import_uses_same_name_for_both() {
        let (file, interner) = parse("import { baz } from './mod';");
        let names = &file.imports[0].names;
        assert_eq!(names.len(), 1);
        assert_eq!(interner.resolve(names[0].imported.0), "baz");
        assert_eq!(interner.resolve(names[0].local.0), "baz");
    }

    #[test]
    fn aliased_export_captures_both_names() {
        let (file, interner) = parse("export { foo as bar };");
        let export = &file.exports[0];
        assert!(matches!(&export.kind, ExportKind::Named));
        assert_eq!(interner.resolve(file.exports[0].names[0].local.0), "foo");
        assert_eq!(interner.resolve(file.exports[0].names[0].exported.0), "bar");
    }

    #[test]
    fn reexport_named_has_correct_kind() {
        let (file, interner) = parse("export { a, b } from './src';");
        assert!(
            matches!(&file.exports[0].kind, ExportKind::ReExportNamed { source } if interner.resolve(source.0) == "./src")
        );
    }

    #[test]
    fn reexport_wildcard_has_correct_kind() {
        let (file, interner) = parse("export * from './src';");
        assert!(
            matches!(&file.exports[0].kind, ExportKind::ReExportWildcard { source } if interner.resolve(source.0) == "./src")
        );
    }

    #[test]
    fn reexport_namespace_has_correct_kind() {
        let (file, interner) = parse("export * as ns from './src';");
        match &file.exports[0].kind {
            ExportKind::ReExportNamespace { source, namespace } => {
                assert_eq!(interner.resolve(source.0), "./src");
                assert_eq!(interner.resolve(namespace.0), "ns");
            }
            other => panic!("expected ReExportNamespace, got {:?}", other),
        }
    }

    #[test]
    fn test_call_with_function_expression_is_extracted() {
        let (file, _) = parse("test('my test', function() {});");
        assert_eq!(file.test_cases.len(), 1);
        assert_eq!(file.test_cases[0].kind, TestCaseKind::Test);
        assert_eq!(file.test_cases[0].name, "my test");
    }

    #[test]
    fn test_call_with_arrow_function_is_extracted() {
        let (file, _) = parse("test('arrow test', () => {});");
        assert_eq!(file.test_cases.len(), 1);
        assert_eq!(file.test_cases[0].kind, TestCaseKind::Test);
    }

    #[test]
    fn symbols_in_function_expression_callback_are_captured() {
        let (file, interner) =
            parse("import { doWork } from './work';\ntest('x', function() { doWork(); });");
        assert_eq!(file.test_cases.len(), 1);
        let syms: Vec<&str> = file.test_cases[0]
            .symbols_used
            .iter()
            .map(|s| interner.resolve(s.0))
            .collect();
        assert!(
            syms.contains(&"doWork"),
            "expected doWork in symbols, got {:?}",
            syms
        );
    }

    #[test]
    fn symbols_in_arrow_callback_are_captured() {
        let (file, interner) =
            parse("import { compute } from './math';\ntest('y', () => { compute(); });");
        assert_eq!(file.test_cases.len(), 1);
        let syms: Vec<&str> = file.test_cases[0]
            .symbols_used
            .iter()
            .map(|s| interner.resolve(s.0))
            .collect();
        assert!(
            syms.contains(&"compute"),
            "expected compute in symbols, got {:?}",
            syms
        );
    }

    #[test]
    fn nested_it_inside_describe_is_extracted() {
        let (file, _) = parse("describe('suite', () => { it('case', () => {}); });");
        assert_eq!(file.test_cases.len(), 2);
        assert_eq!(file.test_cases[0].kind, TestCaseKind::Describe);
        assert_eq!(file.test_cases[0].name, "suite");
        assert_eq!(file.test_cases[1].kind, TestCaseKind::It);
        assert_eq!(file.test_cases[1].name, "case");
    }

    /// Nested `it` inside `describe` with a `function()` callback.
    #[test]
    fn nested_it_inside_describe_with_function_expression_callback() {
        let (file, _) = parse("describe('suite', function() { it('case', () => {}); });");
        assert_eq!(file.test_cases.len(), 2, "expected describe + nested it");
        assert_eq!(file.test_cases[0].kind, TestCaseKind::Describe);
        assert_eq!(file.test_cases[0].name, "suite");
        assert_eq!(file.test_cases[1].kind, TestCaseKind::It);
        assert_eq!(file.test_cases[1].name, "case");
    }

    #[test]
    fn tsx_jsx_parses_without_error() {
        let mut interner = Interner::new();
        let mut diags = DiagnosticBag::new();
        parse_typescript(
            "const A = () => <div/>;",
            file_id(),
            true,
            &mut interner,
            &mut diags,
        );
        assert!(
            diags.diagnostics().is_empty(),
            "TSX should parse JSX without errors: {:?}",
            diags.diagnostics()
        );
    }
}
