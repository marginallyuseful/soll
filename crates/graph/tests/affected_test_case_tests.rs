use std::collections::HashMap;

use filescope_core::path::RootRelativePath;
use filescope_core::Span;
use filescope_core::{FileId, Interner, SymbolId};
use filescope_graph::affected::AffectedSet;
use filescope_graph::types::{EdgeKind, FileEdge, FileNode, ImportGraph};
use filescope_parser::types::{
    ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName, ParsedFile, TestCaseKind,
    TestCaseRecord,
};

/// Helper: intern a path and create a FileNode.
fn add_node(graph: &mut ImportGraph, interner: &mut Interner, path: &str, is_test: bool) -> FileId {
    let file_id = FileId::new(interner.intern(path));
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new(path),
        is_test_file: is_test,
        is_barrel: false,
    });
    file_id
}

/// Helper: add a directed edge with symbols.
fn add_edge_with_symbols(
    graph: &mut ImportGraph,
    from: FileId,
    to: FileId,
    symbols: Vec<SymbolId>,
) {
    graph.add_edge(FileEdge {
        from,
        to,
        symbols,
        is_type_only: false,
        kind: EdgeKind::Resolved,
    });
}

/// Helper: create a minimal ParsedFile with test cases.
fn make_parsed_file(
    file_id: FileId,
    imports: Vec<ImportRecord>,
    exports: Vec<ExportRecord>,
    test_cases: Vec<TestCaseRecord>,
) -> ParsedFile {
    ParsedFile {
        file_id,
        imports,
        exports,
        dynamic_imports: vec![],
        test_cases,
    }
}

fn span() -> Span {
    Span { start: 0, end: 0 }
}

#[test]
fn affected_test_case_basic_symbol_match() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let lib = add_node(&mut graph, &mut interner, "lib.ts", false);
    let test = add_node(&mut graph, &mut interner, "lib.test.ts", true);

    let format_sym = SymbolId::new(interner.intern("format"));

    // test imports format from lib
    add_edge_with_symbols(&mut graph, test, lib, vec![format_sym]);

    // lib exports format
    let lib_parsed = make_parsed_file(
        lib,
        vec![],
        vec![ExportRecord {
            kind: ExportKind::Named,
            names: vec![ExportedName {
                local: format_sym,
                exported: format_sym,
            }],
            is_type_only: false,
            span: span(),
        }],
        vec![],
    );

    // test has a test case that uses format
    let test_parsed = make_parsed_file(
        test,
        vec![ImportRecord {
            specifier: filescope_core::ModuleSpecifier::new(interner.intern("./lib")),
            names: vec![ImportedName {
                local: format_sym,
                imported: format_sym,
            }],
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            span: span(),
        }],
        vec![],
        vec![TestCaseRecord {
            kind: TestCaseKind::Test,
            name: "formats correctly".to_string(),
            symbols_used: vec![format_sym],
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(lib, lib_parsed);
    parsed_files.insert(test, test_parsed);

    let affected = AffectedSet::compute(&[lib], &graph);
    let cases = affected.affected_test_cases(&parsed_files, &graph, &interner);

    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0].test_name, "formats correctly");
    assert_eq!(cases[0].file_id, test);
    assert!(cases[0].affected_symbols.contains(&format_sym));
}

#[test]
fn affected_test_case_unaffected_symbol_not_included() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let lib = add_node(&mut graph, &mut interner, "lib.ts", false);
    let other = add_node(&mut graph, &mut interner, "other.ts", false);
    let test = add_node(&mut graph, &mut interner, "app.test.ts", true);

    let format_sym = SymbolId::new(interner.intern("format"));
    let parse_sym = SymbolId::new(interner.intern("parse"));

    // test imports format from lib and parse from other
    add_edge_with_symbols(&mut graph, test, lib, vec![format_sym]);
    add_edge_with_symbols(&mut graph, test, other, vec![parse_sym]);

    let lib_parsed = make_parsed_file(lib, vec![], vec![], vec![]);
    let other_parsed = make_parsed_file(other, vec![], vec![], vec![]);

    // test has two test cases: one uses format, one uses parse
    let test_parsed = make_parsed_file(
        test,
        vec![],
        vec![],
        vec![
            TestCaseRecord {
                kind: TestCaseKind::Test,
                name: "uses format".to_string(),
                symbols_used: vec![format_sym],
                span: span(),
            },
            TestCaseRecord {
                kind: TestCaseKind::Test,
                name: "uses parse".to_string(),
                symbols_used: vec![parse_sym],
                span: span(),
            },
        ],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(lib, lib_parsed);
    parsed_files.insert(other, other_parsed);
    parsed_files.insert(test, test_parsed);

    // Only lib is changed — only "uses format" should be affected
    let affected = AffectedSet::compute(&[lib], &graph);
    let cases = affected.affected_test_cases(&parsed_files, &graph, &interner);

    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0].test_name, "uses format");
}

#[test]
fn affected_test_case_no_test_files_returns_empty() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let lib = add_node(&mut graph, &mut interner, "lib.ts", false);

    let lib_parsed = make_parsed_file(lib, vec![], vec![], vec![]);
    let mut parsed_files = HashMap::new();
    parsed_files.insert(lib, lib_parsed);

    let affected = AffectedSet::compute(&[lib], &graph);
    let cases = affected.affected_test_cases(&parsed_files, &graph, &interner);

    assert!(cases.is_empty());
}

#[test]
fn affected_test_case_test_with_no_symbol_usage_not_included() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let lib = add_node(&mut graph, &mut interner, "lib.ts", false);
    let test = add_node(&mut graph, &mut interner, "lib.test.ts", true);

    let format_sym = SymbolId::new(interner.intern("format"));
    add_edge_with_symbols(&mut graph, test, lib, vec![format_sym]);

    let lib_parsed = make_parsed_file(lib, vec![], vec![], vec![]);
    let test_parsed = make_parsed_file(
        test,
        vec![],
        vec![],
        vec![TestCaseRecord {
            kind: TestCaseKind::Test,
            name: "does not use any imports".to_string(),
            symbols_used: vec![], // no symbols used
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(lib, lib_parsed);
    parsed_files.insert(test, test_parsed);

    let affected = AffectedSet::compute(&[lib], &graph);
    let cases = affected.affected_test_cases(&parsed_files, &graph, &interner);

    assert!(cases.is_empty());
}

#[test]
fn affected_test_case_describe_block_included() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let lib = add_node(&mut graph, &mut interner, "lib.ts", false);
    let test = add_node(&mut graph, &mut interner, "lib.test.ts", true);

    let logger_sym = SymbolId::new(interner.intern("PLogger"));
    add_edge_with_symbols(&mut graph, test, lib, vec![logger_sym]);

    let lib_parsed = make_parsed_file(lib, vec![], vec![], vec![]);
    let test_parsed = make_parsed_file(
        test,
        vec![],
        vec![],
        vec![TestCaseRecord {
            kind: TestCaseKind::Describe,
            name: "PLogger".to_string(),
            symbols_used: vec![logger_sym],
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(lib, lib_parsed);
    parsed_files.insert(test, test_parsed);

    let affected = AffectedSet::compute(&[lib], &graph);
    let cases = affected.affected_test_cases(&parsed_files, &graph, &interner);

    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0].kind, TestCaseKind::Describe);
}

#[test]
fn affected_test_case_transitive_dependency() {
    let mut graph = ImportGraph::new();
    let mut interner = Interner::new();

    let deep = add_node(&mut graph, &mut interner, "deep.ts", false);
    let mid = add_node(&mut graph, &mut interner, "mid.ts", false);
    let test = add_node(&mut graph, &mut interner, "app.test.ts", true);

    let foo_sym = SymbolId::new(interner.intern("foo"));

    // test → mid → deep
    add_edge_with_symbols(&mut graph, test, mid, vec![foo_sym]);
    add_edge_with_symbols(&mut graph, mid, deep, vec![foo_sym]);

    let deep_parsed = make_parsed_file(deep, vec![], vec![], vec![]);
    let mid_parsed = make_parsed_file(mid, vec![], vec![], vec![]);
    let test_parsed = make_parsed_file(
        test,
        vec![],
        vec![],
        vec![TestCaseRecord {
            kind: TestCaseKind::Test,
            name: "uses foo".to_string(),
            symbols_used: vec![foo_sym],
            span: span(),
        }],
    );

    let mut parsed_files = HashMap::new();
    parsed_files.insert(deep, deep_parsed);
    parsed_files.insert(mid, mid_parsed);
    parsed_files.insert(test, test_parsed);

    // Change deep — mid and test are transitively affected
    let affected = AffectedSet::compute(&[deep], &graph);
    let cases = affected.affected_test_cases(&parsed_files, &graph, &interner);

    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0].test_name, "uses foo");
}
