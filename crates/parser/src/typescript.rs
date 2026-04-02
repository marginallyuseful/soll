use filescope_core::{
    Diagnostic, DiagnosticBag, ErrorCode, FileId, Interner, LineColumn, ModuleSpecifier, Span,
    SymbolId,
};
use tree_sitter::Node;

use std::collections::HashSet;

use crate::types::{
    DynamicImportRecord, ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName,
    ParsedFile, TestCaseKind, TestCaseRecord,
};

/// Parses a TypeScript/TSX source string into a [`ParsedFile`].
///
/// Runs tree-sitter, then extracts static imports, exports, dynamic `import()` calls,
/// and test cases. Parse errors are pushed into `diagnostics` rather than failing,
/// so callers always receive a best-effort result.
///
/// When `is_tsx` is true, uses the TSX grammar which supports JSX syntax;
/// when false, uses the plain TypeScript grammar. Callers should derive
/// this flag from the file extension (`.tsx` vs `.ts`).
pub fn parse_typescript(
    source: &str,
    file_id: FileId,
    is_tsx: bool,
    interner: &mut Interner,
    diagnostics: &mut DiagnosticBag,
) -> ParsedFile {
    let mut parser = tree_sitter::Parser::new();
    let language = if is_tsx {
        &tree_sitter_typescript::LANGUAGE_TSX
    } else {
        &tree_sitter_typescript::LANGUAGE_TYPESCRIPT
    };
    parser
        .set_language(&(*language).into())
        .expect("failed to load grammar");

    let tree = parser.parse(source, None).expect("failed to parse");
    let root = tree.root_node();

    // Collect parse errors from ERROR nodes
    collect_parse_errors(root, source, diagnostics);

    let mut imports = Vec::new();
    let mut exports = Vec::new();
    let mut dynamic_imports = Vec::new();

    extract_imports(root, source, interner, &mut imports);
    extract_exports(root, source, interner, &mut exports);
    extract_dynamic_imports(root, source, interner, &mut dynamic_imports);

    // Collect imported symbol names for test case symbol tracking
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
    extract_test_cases(root, source, interner, &imported_symbols, &mut test_cases);

    ParsedFile {
        file_id,
        imports,
        exports,
        dynamic_imports,
        test_cases,
    }
}

fn extract_imports(
    root: Node,
    source: &str,
    interner: &mut Interner,
    imports: &mut Vec<ImportRecord>,
) {
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if child.kind() == "import_statement" {
            if let Some(record) = extract_import_statement(child, source, interner) {
                imports.push(record);
            }
        }
    }
}

fn extract_import_statement(
    node: Node,
    source: &str,
    interner: &mut Interner,
) -> Option<ImportRecord> {
    let span = Span {
        start: node.start_byte() as u32,
        end: node.end_byte() as u32,
    };

    let specifier_str = find_import_source(node, source)?;
    let specifier = ModuleSpecifier::new(interner.intern(specifier_str));

    let mut names = Vec::new();
    let mut default = None;
    let mut namespace = None;
    let mut has_import_clause = false;
    let mut is_type_only = false;

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "import_clause" {
            has_import_clause = true;
            extract_import_clause(
                child,
                source,
                interner,
                &mut names,
                &mut default,
                &mut namespace,
            );
        } else if child.kind() == "type" || source[child.byte_range()].trim() == "type" {
            is_type_only = true;
        }
    }

    let is_side_effect = !has_import_clause;

    Some(ImportRecord {
        specifier,
        names,
        default,
        namespace,
        is_type_only,
        is_side_effect,
        span,
    })
}

fn find_import_source<'a>(node: Node, source: &'a str) -> Option<&'a str> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "string" {
            return Some(strip_quotes(&source[child.byte_range()]));
        }
    }
    None
}

fn strip_quotes(s: &str) -> &str {
    let s = s.trim();
    if (s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')) {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

fn extract_import_clause(
    node: Node,
    source: &str,
    interner: &mut Interner,
    names: &mut Vec<ImportedName>,
    default: &mut Option<SymbolId>,
    namespace: &mut Option<SymbolId>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "identifier" => {
                let name = &source[child.byte_range()];
                *default = Some(SymbolId::new(interner.intern(name)));
            }
            "named_imports" => {
                extract_named_imports(child, source, interner, names);
            }
            "namespace_import" => {
                let mut inner = child.walk();
                for grandchild in child.children(&mut inner) {
                    if grandchild.kind() == "identifier" {
                        let name = &source[grandchild.byte_range()];
                        *namespace = Some(SymbolId::new(interner.intern(name)));
                    }
                }
            }
            _ => {}
        }
    }
}

fn extract_named_imports(
    node: Node,
    source: &str,
    interner: &mut Interner,
    names: &mut Vec<ImportedName>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "import_specifier" {
            let mut local_name = None;
            let mut imported_name = None;
            let mut has_alias = false;

            let mut inner = child.walk();
            let children: Vec<_> = child.children(&mut inner).collect();

            for grandchild in &children {
                if grandchild.kind() == "identifier" {
                    let name = &source[grandchild.byte_range()];
                    if !has_alias {
                        imported_name = Some(name);
                        local_name = Some(name);
                    } else {
                        local_name = Some(name);
                    }
                } else if grandchild.kind() == "as"
                    || source[grandchild.byte_range()].trim() == "as"
                {
                    has_alias = true;
                }
            }

            if let (Some(local), Some(imported)) = (local_name, imported_name) {
                names.push(ImportedName {
                    local: SymbolId::new(interner.intern(local)),
                    imported: SymbolId::new(interner.intern(imported)),
                });
            }
        }
    }
}

fn extract_dynamic_imports(
    root: Node,
    source: &str,
    interner: &mut Interner,
    dynamic_imports: &mut Vec<DynamicImportRecord>,
) {
    extract_dynamic_imports_recursive(root, source, interner, dynamic_imports);
}

fn extract_dynamic_imports_recursive(
    node: Node,
    source: &str,
    interner: &mut Interner,
    dynamic_imports: &mut Vec<DynamicImportRecord>,
) {
    // Look for call_expression with import as the function
    if node.kind() == "call_expression" {
        let mut cursor = node.walk();
        let children: Vec<_> = node.children(&mut cursor).collect();

        if let Some(first) = children.first() {
            if first.kind() == "import" {
                // This is import(...) — find the argument
                if let Some(args) = children.get(1) {
                    if args.kind() == "arguments" {
                        let mut arg_cursor = args.walk();
                        for arg in args.children(&mut arg_cursor) {
                            if arg.kind() == "string" {
                                let specifier_str = strip_quotes(&source[arg.byte_range()]);
                                dynamic_imports.push(DynamicImportRecord {
                                    specifier: ModuleSpecifier::new(interner.intern(specifier_str)),
                                    span: Span {
                                        start: node.start_byte() as u32,
                                        end: node.end_byte() as u32,
                                    },
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // Recurse into children
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        extract_dynamic_imports_recursive(child, source, interner, dynamic_imports);
    }
}

fn extract_exports(
    root: Node,
    source: &str,
    interner: &mut Interner,
    exports: &mut Vec<ExportRecord>,
) {
    let mut cursor = root.walk();
    for child in root.children(&mut cursor) {
        if child.kind() == "export_statement" {
            if let Some(record) = extract_export_statement(child, source, interner) {
                exports.push(record);
            }
        }
    }
}

fn extract_export_statement(
    node: Node,
    source: &str,
    interner: &mut Interner,
) -> Option<ExportRecord> {
    let span = Span {
        start: node.start_byte() as u32,
        end: node.end_byte() as u32,
    };

    let mut cursor = node.walk();
    let children: Vec<_> = node.children(&mut cursor).collect();

    // Check for "default" keyword
    let has_default = children.iter().any(|c| c.kind() == "default");

    // Check for re-export source (export ... from 'source')
    let has_source = find_import_source(node, source).is_some();

    // Check for type-only export
    let is_type_only = children
        .iter()
        .any(|c| c.kind() == "type" || source[c.byte_range()].trim() == "type");

    if has_source {
        return extract_reexport(&children, node, source, interner, is_type_only, span);
    }

    if has_default {
        // Default export
        return extract_default_export(&children, source, interner, is_type_only, span);
    }

    // Check for export clause: export { a, b }
    for child in &children {
        if child.kind() == "export_clause" {
            let names = extract_export_clause(*child, source, interner);
            return Some(ExportRecord {
                kind: ExportKind::Named,
                names,
                is_type_only,
                span,
            });
        }
    }

    // Inline export: export const/function/class/interface/type/enum
    extract_inline_export(&children, source, interner, is_type_only, span)
}

fn extract_reexport(
    children: &[Node],
    node: Node,
    source: &str,
    interner: &mut Interner,
    is_type_only: bool,
    span: Span,
) -> Option<ExportRecord> {
    let source_str = find_import_source(node, source)?;
    let source_specifier = ModuleSpecifier::new(interner.intern(source_str));

    // Check for namespace re-export: export * as Foo from 'x'
    let ns_export = children.iter().find(|c| c.kind() == "namespace_export");
    if let Some(ns_node) = ns_export {
        let mut walker = ns_node.walk();
        let ns_name = ns_node
            .children(&mut walker)
            .find(|c| c.kind() == "identifier")
            .map(|c| &source[c.byte_range()]);
        if let Some(name) = ns_name {
            return Some(ExportRecord {
                kind: ExportKind::ReExportNamespace {
                    source: source_specifier,
                    namespace: SymbolId::new(interner.intern(name)),
                },
                names: vec![],
                is_type_only,
                span,
            });
        }
    }

    // Check for wildcard: export * from 'x'
    let has_wildcard = children.iter().any(|c| c.kind() == "*");

    if has_wildcard {
        return Some(ExportRecord {
            kind: ExportKind::ReExportWildcard {
                source: source_specifier,
            },
            names: vec![],
            is_type_only,
            span,
        });
    }

    // Named re-export: export { a, b } from 'x'
    for child in children {
        if child.kind() == "export_clause" {
            let names = extract_export_clause(*child, source, interner);
            return Some(ExportRecord {
                kind: ExportKind::ReExportNamed {
                    source: source_specifier,
                },
                names,
                is_type_only,
                span,
            });
        }
    }

    None
}

fn extract_default_export(
    children: &[Node],
    source: &str,
    interner: &mut Interner,
    is_type_only: bool,
    span: Span,
) -> Option<ExportRecord> {
    let mut names = Vec::new();

    for child in children {
        match child.kind() {
            "function_declaration" | "generator_function_declaration" => {
                if let Some(name) = find_declaration_name(*child, source) {
                    let sym = SymbolId::new(interner.intern(name));
                    names.push(ExportedName {
                        local: sym,
                        exported: SymbolId::new(interner.intern("default")),
                    });
                }
            }
            "class_declaration" => {
                if let Some(name) = find_declaration_name(*child, source) {
                    let sym = SymbolId::new(interner.intern(name));
                    names.push(ExportedName {
                        local: sym,
                        exported: SymbolId::new(interner.intern("default")),
                    });
                }
            }
            _ => {}
        }
    }

    Some(ExportRecord {
        kind: ExportKind::Default,
        names,
        is_type_only,
        span,
    })
}

fn extract_inline_export(
    children: &[Node],
    source: &str,
    interner: &mut Interner,
    is_type_only: bool,
    span: Span,
) -> Option<ExportRecord> {
    for child in children {
        match child.kind() {
            "lexical_declaration" => {
                // export const x = ..., export let y = ...
                let names = extract_lexical_declaration_names(*child, source, interner);
                if !names.is_empty() {
                    return Some(ExportRecord {
                        kind: ExportKind::Named,
                        names,
                        is_type_only,
                        span,
                    });
                }
            }
            "function_declaration" | "generator_function_declaration" => {
                if let Some(name) = find_declaration_name(*child, source) {
                    let sym = SymbolId::new(interner.intern(name));
                    return Some(ExportRecord {
                        kind: ExportKind::Named,
                        names: vec![ExportedName {
                            local: sym,
                            exported: sym,
                        }],
                        is_type_only,
                        span,
                    });
                }
            }
            "class_declaration" | "abstract_class_declaration" => {
                if let Some(name) = find_declaration_name(*child, source) {
                    let sym = SymbolId::new(interner.intern(name));
                    return Some(ExportRecord {
                        kind: ExportKind::Named,
                        names: vec![ExportedName {
                            local: sym,
                            exported: sym,
                        }],
                        is_type_only,
                        span,
                    });
                }
            }
            "interface_declaration" => {
                if let Some(name) = find_declaration_name(*child, source) {
                    let sym = SymbolId::new(interner.intern(name));
                    return Some(ExportRecord {
                        kind: ExportKind::Named,
                        names: vec![ExportedName {
                            local: sym,
                            exported: sym,
                        }],
                        is_type_only,
                        span,
                    });
                }
            }
            "type_alias_declaration" => {
                if let Some(name) = find_type_alias_name(*child, source) {
                    let sym = SymbolId::new(interner.intern(name));
                    return Some(ExportRecord {
                        kind: ExportKind::Named,
                        names: vec![ExportedName {
                            local: sym,
                            exported: sym,
                        }],
                        is_type_only,
                        span,
                    });
                }
            }
            "enum_declaration" => {
                if let Some(name) = find_declaration_name(*child, source) {
                    let sym = SymbolId::new(interner.intern(name));
                    return Some(ExportRecord {
                        kind: ExportKind::Named,
                        names: vec![ExportedName {
                            local: sym,
                            exported: sym,
                        }],
                        is_type_only,
                        span,
                    });
                }
            }
            _ => {}
        }
    }
    None
}

fn find_declaration_name<'a>(node: Node, source: &'a str) -> Option<&'a str> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "identifier" || child.kind() == "type_identifier" {
            return Some(&source[child.byte_range()]);
        }
    }
    None
}

fn find_type_alias_name<'a>(node: Node, source: &'a str) -> Option<&'a str> {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "type_identifier" || child.kind() == "identifier" {
            return Some(&source[child.byte_range()]);
        }
    }
    None
}

fn extract_lexical_declaration_names(
    node: Node,
    source: &str,
    interner: &mut Interner,
) -> Vec<ExportedName> {
    let mut names = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "variable_declarator" {
            let mut inner = child.walk();
            for grandchild in child.children(&mut inner) {
                if grandchild.kind() == "identifier" {
                    let name = &source[grandchild.byte_range()];
                    let sym = SymbolId::new(interner.intern(name));
                    names.push(ExportedName {
                        local: sym,
                        exported: sym,
                    });
                    break;
                }
            }
        }
    }
    names
}

fn collect_parse_errors(root: Node, _source: &str, diagnostics: &mut DiagnosticBag) {
    collect_parse_errors_recursive(root, diagnostics);
}

fn collect_parse_errors_recursive(node: Node, diagnostics: &mut DiagnosticBag) {
    if node.is_error() || node.is_missing() {
        let pos = node.start_position();
        diagnostics.push(
            Diagnostic::new(ErrorCode::ParseError, "syntax error")
                .with_span(Span {
                    start: node.start_byte() as u32,
                    end: node.end_byte() as u32,
                })
                .with_location(LineColumn {
                    line: (pos.row + 1) as u32,
                    column: (pos.column + 1) as u32,
                }),
        );
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_parse_errors_recursive(child, diagnostics);
    }
}

fn extract_export_clause(node: Node, source: &str, interner: &mut Interner) -> Vec<ExportedName> {
    let mut names = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "export_specifier" {
            let mut local_name = None;
            let mut exported_name = None;
            let mut has_alias = false;

            let mut inner = child.walk();
            let children: Vec<_> = child.children(&mut inner).collect();

            for grandchild in &children {
                if grandchild.kind() == "identifier" {
                    let name = &source[grandchild.byte_range()];
                    if !has_alias {
                        local_name = Some(name);
                        exported_name = Some(name);
                    } else {
                        exported_name = Some(name);
                    }
                } else if grandchild.kind() == "as"
                    || source[grandchild.byte_range()].trim() == "as"
                {
                    has_alias = true;
                }
            }

            if let (Some(local), Some(exported)) = (local_name, exported_name) {
                names.push(ExportedName {
                    local: SymbolId::new(interner.intern(local)),
                    exported: SymbolId::new(interner.intern(exported)),
                });
            }
        }
    }
    names
}

fn extract_test_cases(
    node: Node,
    source: &str,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    test_cases: &mut Vec<TestCaseRecord>,
) {
    extract_test_cases_recursive(node, source, interner, imported_symbols, test_cases);
}

fn extract_test_cases_recursive(
    node: Node,
    source: &str,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    test_cases: &mut Vec<TestCaseRecord>,
) {
    // Try to extract a test call from this node
    if node.kind() == "expression_statement" {
        let mut cursor = node.walk();
        let found = node
            .children(&mut cursor)
            .find(|c| c.kind() == "call_expression");
        if let Some(call) = found {
            if try_extract_and_recurse_test_call(
                call,
                source,
                interner,
                imported_symbols,
                test_cases,
            ) {
                return; // Already recursed into the callback body
            }
        }
    } else if node.kind() == "call_expression"
        && try_extract_and_recurse_test_call(node, source, interner, imported_symbols, test_cases)
    {
        return; // Already recursed into the callback body
    }

    // Recurse into children
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        extract_test_cases_recursive(child, source, interner, imported_symbols, test_cases);
    }
}

/// Try to extract a test call. If successful, recurse into the callback body
/// for nested test cases and return true. Otherwise return false.
fn try_extract_and_recurse_test_call(
    call: Node,
    source: &str,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
    test_cases: &mut Vec<TestCaseRecord>,
) -> bool {
    if let Some((kind, name)) = try_extract_test_call(call, source) {
        let span = Span {
            start: call.start_byte() as u32,
            end: call.end_byte() as u32,
        };

        let symbols_used = find_symbols_in_call(call, source, interner, imported_symbols);

        test_cases.push(TestCaseRecord {
            kind,
            name,
            symbols_used,
            span,
        });

        // Recurse into the callback body for nested test cases
        let mut cursor = call.walk();
        let children: Vec<_> = call.children(&mut cursor).collect();
        if let Some(args) = children.get(1) {
            if args.kind() == "arguments" {
                let mut arg_cursor = args.walk();
                for arg in args.children(&mut arg_cursor) {
                    if arg.kind() == "arrow_function" || arg.kind() == "function_expression" {
                        extract_test_cases_recursive(
                            arg,
                            source,
                            interner,
                            imported_symbols,
                            test_cases,
                        );
                    }
                }
            }
        }

        return true;
    }
    false
}

fn try_extract_test_call(node: Node, source: &str) -> Option<(TestCaseKind, String)> {
    let mut cursor = node.walk();
    let children: Vec<_> = node.children(&mut cursor).collect();

    // First child should be the function name (identifier)
    let func = children.first()?;
    let func_name = if func.kind() == "identifier" {
        &source[func.byte_range()]
    } else {
        return None;
    };

    let kind = match func_name {
        "describe" => TestCaseKind::Describe,
        "it" => TestCaseKind::It,
        "test" => TestCaseKind::Test,
        _ => return None,
    };

    // Second child should be arguments
    let args = children.get(1)?;
    if args.kind() != "arguments" {
        return None;
    }

    // First argument should be a string (test name)
    let mut arg_cursor = args.walk();
    for arg in args.children(&mut arg_cursor) {
        if arg.kind() == "string" {
            let name = strip_quotes(&source[arg.byte_range()]).to_string();
            return Some((kind, name));
        }
    }

    None
}

fn find_symbols_in_call(
    call_node: Node,
    source: &str,
    interner: &mut Interner,
    imported_symbols: &HashSet<String>,
) -> Vec<SymbolId> {
    let mut found = HashSet::new();

    // Find the callback argument (arrow function or function expression)
    let mut cursor = call_node.walk();
    let children: Vec<_> = call_node.children(&mut cursor).collect();

    if let Some(args) = children.get(1) {
        if args.kind() == "arguments" {
            let mut arg_cursor = args.walk();
            for arg in args.children(&mut arg_cursor) {
                if arg.kind() == "arrow_function" || arg.kind() == "function_expression" {
                    collect_identifiers(arg, source, imported_symbols, &mut found);
                }
            }
        }
    }

    found
        .into_iter()
        .map(|name| SymbolId::new(interner.intern(&name)))
        .collect()
}

fn collect_identifiers(
    node: Node,
    source: &str,
    imported_symbols: &HashSet<String>,
    found: &mut HashSet<String>,
) {
    if node.kind() == "identifier" {
        let name = &source[node.byte_range()];
        if imported_symbols.contains(name) {
            found.insert(name.to_string());
        }
    }

    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_identifiers(child, source, imported_symbols, found);
    }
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

    // --- strip_quotes: single-quoted strings ---

    #[test]
    fn single_quoted_specifier_is_stripped() {
        // Kills the `||` → `&&` mutant in strip_quotes: single-quoted strings
        // are only handled by the second condition joined with `||`.
        let (file, interner) = parse("import './foo';");
        assert_eq!(interner.resolve(file.imports[0].specifier.0), "./foo");
    }

    #[test]
    fn double_quoted_specifier_is_stripped() {
        let (file, interner) = parse("import \"./bar\";");
        assert_eq!(interner.resolve(file.imports[0].specifier.0), "./bar");
    }

    // --- extract_import_statement: type-only ---

    #[test]
    fn import_type_sets_is_type_only() {
        // Kills the `||` → `&&` mutant on the `"type"` keyword check.
        let (file, _) = parse("import type { Foo } from './types';");
        assert!(file.imports[0].is_type_only);
    }

    #[test]
    fn regular_import_is_not_type_only() {
        let (file, _) = parse("import { Foo } from './types';");
        assert!(!file.imports[0].is_type_only);
    }

    // --- extract_named_imports: aliased import ---

    #[test]
    fn aliased_import_captures_both_names() {
        // Kills the `||` → `&&` mutant on the `"as"` keyword check.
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

    // --- extract_export_clause: aliased export ---

    #[test]
    fn aliased_export_captures_both_names() {
        // Kills the `||` → `&&` mutant on the `"as"` keyword check in export_clause.
        let (file, interner) = parse("export { foo as bar };");
        let export = &file.exports[0];
        assert!(matches!(&export.kind, ExportKind::Named));
        assert_eq!(interner.resolve(file.exports[0].names[0].local.0), "foo");
        assert_eq!(interner.resolve(file.exports[0].names[0].exported.0), "bar");
    }

    // --- extract_export_statement: re-export kinds ---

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

    // --- try_extract_and_recurse_test_call: function_expression callback ---

    #[test]
    fn test_call_with_function_expression_is_extracted() {
        // Kills the `||` → `&&` or deletion mutant on `"function_expression"` in
        // try_extract_and_recurse_test_call and find_symbols_in_call.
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
        // Kills the `||` → `&&` mutant in find_symbols_in_call for function_expression.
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

    // --- extract_test_cases_recursive: nested describe/it ---

    #[test]
    fn nested_it_inside_describe_is_extracted() {
        // Kills the `&&` → `||` mutant in extract_test_cases_recursive.
        let (file, _) = parse("describe('suite', () => { it('case', () => {}); });");
        assert_eq!(file.test_cases.len(), 2);
        assert_eq!(file.test_cases[0].kind, TestCaseKind::Describe);
        assert_eq!(file.test_cases[0].name, "suite");
        assert_eq!(file.test_cases[1].kind, TestCaseKind::It);
        assert_eq!(file.test_cases[1].name, "case");
    }

    // --- strip_quotes: mismatched quotes must not be stripped ---

    /// Kills `replace && with || in strip_quotes` at the first `&&`:
    /// a string starting with `"` but ending with `'` must be returned unchanged.
    #[test]
    fn mismatched_double_open_single_close_not_stripped() {
        assert_eq!(strip_quotes("\"hello'"), "\"hello'");
    }

    /// Kills `replace && with || in strip_quotes` at the second `&&`:
    /// a string starting with `'` but ending with `"` must be returned unchanged.
    #[test]
    fn mismatched_single_open_double_close_not_stripped() {
        assert_eq!(strip_quotes("'hello\""), "'hello\"");
    }

    // --- try_extract_and_recurse_test_call: function_expression callback ---

    /// Kills `replace == with != in try_extract_and_recurse_test_call` on the
    /// `arg.kind() == "function_expression"` guard.
    ///
    /// When a `describe` uses a `function()` callback and the callback body
    /// contains a nested `it(...)`, the nested test must be extracted.
    /// With the mutant (`!= "function_expression"`), we would skip recursing
    /// into function_expression callbacks and miss the inner `it`.
    #[test]
    fn nested_it_inside_describe_with_function_expression_callback() {
        let (file, _) = parse("describe('suite', function() { it('case', () => {}); });");
        assert_eq!(file.test_cases.len(), 2, "expected describe + nested it");
        assert_eq!(file.test_cases[0].kind, TestCaseKind::Describe);
        assert_eq!(file.test_cases[0].name, "suite");
        assert_eq!(file.test_cases[1].kind, TestCaseKind::It);
        assert_eq!(file.test_cases[1].name, "case");
    }

    // --- TSX: JSX syntax parsed without error ---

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
