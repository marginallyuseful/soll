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
    ParsedFile,
};

/// Parses a TypeScript/TSX source string into a [`ParsedFile`].
///
/// Uses oxc_parser for fast, accurate parsing. Extracts static imports, exports,
/// and dynamic `import()` calls. Parse errors are pushed into `diagnostics` rather
/// than failing, so callers always receive a best-effort result.
///
/// Test case extraction is no longer performed here — it is delegated to
/// [`filescope_facts::custom::test_case::TestCaseCollector`] which runs after
/// the core parse via the [`FactCollectorRegistry`] pipeline. The returned
/// [`ParsedFile`] always has `test_cases: Vec::new()`.
///
/// When `is_tsx` is true, uses the TSX source type which supports JSX syntax.
/// When `is_dts` is true, uses the ambient declaration source type which
/// tolerates `declare` statements without initializers (e.g. `declare const x: number;`).
/// When both are false, uses the plain TypeScript source type. Callers should
/// derive these flags from the file extension (`.tsx`, `.d.ts`, or `.ts`).
pub fn parse_typescript(
    source: &str,
    file_id: FileId,
    is_tsx: bool,
    is_dts: bool,
    interner: &mut Interner,
    diagnostics: &mut DiagnosticBag,
) -> ParsedFile {
    // The Allocator owns all arena-allocated AST nodes. It must outlive all references
    // to AST data — we extract everything we need (intern strings, copy spans) before
    // it is dropped at the end of this function.
    let allocator = Allocator::default();

    let source_type = if is_tsx {
        SourceType::tsx()
    } else if is_dts {
        SourceType::d_ts()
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

    ParsedFile {
        file_id,
        imports,
        exports,
        dynamic_imports,
        // Test case extraction is delegated to TestCaseCollector via the
        // FactCollectorRegistry pipeline in extract_file_fact (FC-005).
        test_cases: Vec::new(),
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
    use crate::types::ExportKind;

    fn file_id() -> FileId {
        FileId::new(InternId(0))
    }

    fn parse(src: &str) -> (ParsedFile, Interner) {
        let mut interner = Interner::new();
        let mut diags = DiagnosticBag::new();
        let file = parse_typescript(src, file_id(), false, false, &mut interner, &mut diags);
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

    /// Verifies that parse_typescript no longer extracts test cases —
    /// that responsibility is now handled by TestCaseCollector (FC-005).
    #[test]
    fn test_cases_are_not_extracted_by_parse_typescript() {
        let (file, _) = parse("test('my test', function() {}); describe('suite', () => {});");
        assert!(
            file.test_cases.is_empty(),
            "parse_typescript must not extract test cases; use TestCaseCollector instead"
        );
    }

    #[test]
    fn tsx_jsx_parses_without_error() {
        let mut interner = Interner::new();
        let mut diags = DiagnosticBag::new();
        parse_typescript(
            "const A = () => <div/>;",
            file_id(),
            true,
            false,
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
