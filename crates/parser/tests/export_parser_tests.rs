//! Tests for the lightweight TypeScript export parser (LPARSE-005, LPARSE-006).

use filescope_core::{DiagnosticBag, FileId, Interner};
use filescope_parser::ts_parser::parse_typescript;
use filescope_parser::types::ExportKind;

fn parse(source: &str) -> (filescope_parser::ParsedFile, Interner) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("test.ts"));
    let parsed = parse_typescript(
        source,
        file_id,
        false,
        false,
        &mut interner,
        &mut diagnostics,
    );
    (parsed, interner)
}

// ── LPARSE-005: Export clauses and re-exports ────────────────────────────────

#[test]
fn export_clause_parser_named_list() {
    let (parsed, interner) = parse("export { a, b };");
    assert_eq!(parsed.exports.len(), 1);
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert!(!exp.is_type_only);
    assert_eq!(exp.names.len(), 2);
    assert_eq!(interner.resolve(exp.names[0].local.0), "a");
    assert_eq!(interner.resolve(exp.names[1].local.0), "b");
}

#[test]
fn export_clause_parser_named_with_alias() {
    let (parsed, interner) = parse("export { foo as bar };");
    assert_eq!(parsed.exports.len(), 1);
    let exp = &parsed.exports[0];
    assert_eq!(exp.names.len(), 1);
    assert_eq!(interner.resolve(exp.names[0].local.0), "foo");
    assert_eq!(interner.resolve(exp.names[0].exported.0), "bar");
}

#[test]
fn export_clause_parser_reexport_named() {
    let (parsed, interner) = parse("export { a, b } from './mod';");
    assert_eq!(parsed.exports.len(), 1);
    match &parsed.exports[0].kind {
        ExportKind::ReExportNamed { source } => {
            assert_eq!(interner.resolve(source.0), "./mod");
        }
        other => panic!("expected ReExportNamed, got {:?}", other),
    }
    assert_eq!(parsed.exports[0].names.len(), 2);
}

#[test]
fn export_clause_parser_reexport_wildcard() {
    let (parsed, interner) = parse("export * from './mod';");
    assert_eq!(parsed.exports.len(), 1);
    match &parsed.exports[0].kind {
        ExportKind::ReExportWildcard { source } => {
            assert_eq!(interner.resolve(source.0), "./mod");
        }
        other => panic!("expected ReExportWildcard, got {:?}", other),
    }
}

#[test]
fn export_clause_parser_reexport_namespace() {
    let (parsed, interner) = parse("export * as ns from './mod';");
    assert_eq!(parsed.exports.len(), 1);
    match &parsed.exports[0].kind {
        ExportKind::ReExportNamespace { source, namespace } => {
            assert_eq!(interner.resolve(source.0), "./mod");
            assert_eq!(interner.resolve(namespace.0), "ns");
        }
        other => panic!("expected ReExportNamespace, got {:?}", other),
    }
}

#[test]
fn export_clause_parser_type_only_clause() {
    let (parsed, interner) = parse("export type { Foo };");
    assert_eq!(parsed.exports.len(), 1);
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert!(exp.is_type_only);
    assert_eq!(interner.resolve(exp.names[0].local.0), "Foo");
}

#[test]
fn export_clause_parser_type_only_wildcard() {
    let (parsed, interner) = parse("export type * from './mod';");
    assert_eq!(parsed.exports.len(), 1);
    assert!(matches!(
        parsed.exports[0].kind,
        ExportKind::ReExportWildcard { .. }
    ));
    assert!(parsed.exports[0].is_type_only);
    match &parsed.exports[0].kind {
        ExportKind::ReExportWildcard { source } => {
            assert_eq!(interner.resolve(source.0), "./mod");
        }
        _ => unreachable!(),
    }
}

#[test]
fn export_clause_parser_type_only_namespace_reexport() {
    let (parsed, interner) = parse("export type * as ns from './mod';");
    assert_eq!(parsed.exports.len(), 1);
    assert!(parsed.exports[0].is_type_only);
    match &parsed.exports[0].kind {
        ExportKind::ReExportNamespace { source, namespace } => {
            assert_eq!(interner.resolve(source.0), "./mod");
            assert_eq!(interner.resolve(namespace.0), "ns");
        }
        other => panic!("expected ReExportNamespace, got {:?}", other),
    }
}

#[test]
fn export_clause_parser_per_specifier_type_modifier() {
    let (parsed, interner) = parse("export { type Foo, bar };");
    assert_eq!(parsed.exports.len(), 1);
    let exp = &parsed.exports[0];
    assert!(!exp.is_type_only); // statement-level is NOT type-only
    assert_eq!(exp.names.len(), 2);
    let names: Vec<&str> = exp
        .names
        .iter()
        .map(|n| interner.resolve(n.local.0))
        .collect();
    assert!(names.contains(&"Foo"));
    assert!(names.contains(&"bar"));
}

// ── LPARSE-006: Export declarations and default exports ──────────────────────

#[test]
fn export_decl_parser_const() {
    let (parsed, interner) = parse("export const x = 1;");
    assert_eq!(parsed.exports.len(), 1);
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert_eq!(interner.resolve(exp.names[0].local.0), "x");
}

#[test]
fn export_decl_parser_function() {
    let (parsed, interner) = parse("export function foo() {}");
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(interner.resolve(parsed.exports[0].names[0].local.0), "foo");
}

#[test]
fn export_decl_parser_class() {
    let (parsed, interner) = parse("export class Foo {}");
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(interner.resolve(parsed.exports[0].names[0].local.0), "Foo");
}

#[test]
fn export_decl_parser_interface() {
    let (parsed, interner) = parse("export interface IFoo {}");
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(interner.resolve(parsed.exports[0].names[0].local.0), "IFoo");
}

#[test]
fn export_decl_parser_type_alias() {
    let (parsed, interner) = parse("export type Foo = string;");
    assert_eq!(parsed.exports.len(), 1);
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Named));
    assert!(exp.is_type_only);
    assert_eq!(interner.resolve(exp.names[0].local.0), "Foo");
}

#[test]
fn export_decl_parser_enum() {
    let (parsed, interner) = parse("export enum Color { Red }");
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(
        interner.resolve(parsed.exports[0].names[0].local.0),
        "Color"
    );
}

#[test]
fn export_decl_parser_default_expression() {
    let (parsed, _) = parse("export default 42;");
    assert_eq!(parsed.exports.len(), 1);
    assert!(matches!(parsed.exports[0].kind, ExportKind::Default));
    assert!(parsed.exports[0].names.is_empty());
}

#[test]
fn export_decl_parser_default_named_function() {
    let (parsed, interner) = parse("export default function foo() {}");
    assert_eq!(parsed.exports.len(), 1);
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Default));
    assert_eq!(exp.names.len(), 1);
    assert_eq!(interner.resolve(exp.names[0].local.0), "foo");
    assert_eq!(interner.resolve(exp.names[0].exported.0), "default");
}

#[test]
fn export_decl_parser_default_named_class() {
    let (parsed, interner) = parse("export default class Foo {}");
    assert_eq!(parsed.exports.len(), 1);
    let exp = &parsed.exports[0];
    assert!(matches!(exp.kind, ExportKind::Default));
    assert_eq!(interner.resolve(exp.names[0].local.0), "Foo");
    assert_eq!(interner.resolve(exp.names[0].exported.0), "default");
}

#[test]
fn export_decl_parser_default_anonymous_function() {
    let (parsed, _) = parse("export default function() {}");
    assert_eq!(parsed.exports.len(), 1);
    assert!(matches!(parsed.exports[0].kind, ExportKind::Default));
    assert!(parsed.exports[0].names.is_empty());
}

#[test]
fn export_decl_parser_default_anonymous_class() {
    let (parsed, _) = parse("export default class {}");
    assert_eq!(parsed.exports.len(), 1);
    assert!(matches!(parsed.exports[0].kind, ExportKind::Default));
    assert!(parsed.exports[0].names.is_empty());
}

#[test]
fn export_decl_parser_type_disambiguation() {
    // Type alias vs type-only clause
    let (alias, interner_a) = parse("export type Foo = string;");
    let (clause, interner_c) = parse("export type { Foo };");

    assert!(alias.exports[0].is_type_only);
    assert_eq!(interner_a.resolve(alias.exports[0].names[0].local.0), "Foo");

    assert!(clause.exports[0].is_type_only);
    assert_eq!(
        interner_c.resolve(clause.exports[0].names[0].local.0),
        "Foo"
    );
}

#[test]
fn export_decl_parser_multiple_exports_collected() {
    let source = "export const x = 1;\nexport function foo() {}\nexport class Bar {}\nexport default 42;\nexport * from './mod';";
    let (parsed, _) = parse(source);
    assert_eq!(parsed.exports.len(), 5, "got {:?}", parsed.exports);
    assert!(matches!(parsed.exports[0].kind, ExportKind::Named));
    assert!(matches!(parsed.exports[1].kind, ExportKind::Named));
    assert!(matches!(parsed.exports[2].kind, ExportKind::Named));
    assert!(matches!(parsed.exports[3].kind, ExportKind::Default));
    assert!(matches!(
        parsed.exports[4].kind,
        ExportKind::ReExportWildcard { .. }
    ));
}
