use filescope_core::{FileId, InternId, Interner, ModuleSpecifier, Span, SymbolId};
use filescope_parser::types::*;

#[test]
fn parser_types_import_record_construction() {
    let mut interner = Interner::new();
    let specifier = ModuleSpecifier::new(interner.intern("@scope/logger"));
    let local = SymbolId::new(interner.intern("PLogger"));
    let imported = SymbolId::new(interner.intern("PLogger"));

    let record = ImportRecord {
        specifier,
        names: vec![ImportedName { local, imported }],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: false,
        span: Span { start: 0, end: 40 },
    };

    assert_eq!(record.names.len(), 1);
    assert_eq!(record.names[0].local, local);
    assert!(!record.is_type_only);
    assert!(!record.is_side_effect);
}

#[test]
fn parser_types_import_record_with_default() {
    let mut interner = Interner::new();
    let specifier = ModuleSpecifier::new(interner.intern("./module"));
    let default_name = SymbolId::new(interner.intern("myDefault"));

    let record = ImportRecord {
        specifier,
        names: vec![],
        default: Some(default_name),
        namespace: None,
        is_type_only: false,
        is_side_effect: false,
        span: Span { start: 0, end: 30 },
    };

    assert!(record.default.is_some());
    assert_eq!(record.default.unwrap(), default_name);
}

#[test]
fn parser_types_import_record_namespace() {
    let mut interner = Interner::new();
    let specifier = ModuleSpecifier::new(interner.intern("@actions/core"));
    let ns = SymbolId::new(interner.intern("core"));

    let record = ImportRecord {
        specifier,
        names: vec![],
        default: None,
        namespace: Some(ns),
        is_type_only: false,
        is_side_effect: false,
        span: Span { start: 0, end: 35 },
    };

    assert!(record.namespace.is_some());
    assert_eq!(record.namespace.unwrap(), ns);
}

#[test]
fn parser_types_export_kind_variants() {
    let mut interner = Interner::new();
    let source = ModuleSpecifier::new(interner.intern("./module"));

    let named = ExportKind::Named;
    let default = ExportKind::Default;
    let reexport_named = ExportKind::ReExportNamed { source };
    let reexport_wildcard = ExportKind::ReExportWildcard { source };

    assert_ne!(named, default);
    assert_ne!(reexport_named, reexport_wildcard);
}

#[test]
fn parser_types_export_record_construction() {
    let mut interner = Interner::new();
    let local = SymbolId::new(interner.intern("foo"));
    let exported = SymbolId::new(interner.intern("bar"));

    let record = ExportRecord {
        kind: ExportKind::Named,
        names: vec![ExportedName { local, exported }],
        is_type_only: false,
        span: Span { start: 0, end: 25 },
    };

    assert_eq!(record.names.len(), 1);
    assert_eq!(record.names[0].local, local);
    assert_eq!(record.names[0].exported, exported);
}

#[test]
fn parser_types_dynamic_import_record() {
    let mut interner = Interner::new();
    let specifier = ModuleSpecifier::new(interner.intern("./lazy-module"));

    let record = DynamicImportRecord {
        specifier,
        span: Span { start: 10, end: 40 },
    };

    assert_eq!(record.specifier, specifier);
    assert_eq!(record.span.start, 10);
}

#[test]
fn parser_types_test_case_kind_variants() {
    let describe = TestCaseKind::Describe;
    let it = TestCaseKind::It;
    let test = TestCaseKind::Test;

    assert_ne!(describe, it);
    assert_ne!(it, test);
    assert_ne!(describe, test);
}

#[test]
fn parser_types_test_case_record() {
    let mut interner = Interner::new();
    let sym = SymbolId::new(interner.intern("PLogger"));

    let record = TestCaseRecord {
        kind: TestCaseKind::It,
        name: "logs messages".to_string(),
        symbols_used: vec![sym],
        span: Span {
            start: 100,
            end: 200,
        },
    };

    assert_eq!(record.kind, TestCaseKind::It);
    assert_eq!(record.name, "logs messages");
    assert_eq!(record.symbols_used.len(), 1);
}

#[test]
fn parser_types_parsed_file_construction() {
    let file_id = FileId::new(InternId(0));

    let parsed = ParsedFile {
        file_id,
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        test_cases: vec![],
    };

    assert_eq!(parsed.file_id, file_id);
    assert!(parsed.imports.is_empty());
    assert!(parsed.exports.is_empty());
    assert!(parsed.dynamic_imports.is_empty());
    assert!(parsed.test_cases.is_empty());
}

#[test]
fn parser_types_import_record_equality() {
    let mut interner = Interner::new();
    let specifier = ModuleSpecifier::new(interner.intern("./a"));

    let r1 = ImportRecord {
        specifier,
        names: vec![],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: true,
        span: Span { start: 0, end: 10 },
    };
    let r2 = ImportRecord {
        specifier,
        names: vec![],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: true,
        span: Span { start: 0, end: 10 },
    };
    assert_eq!(r1, r2);
}
