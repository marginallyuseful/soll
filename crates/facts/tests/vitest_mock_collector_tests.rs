//! Tests for `VitestMockCollector`.
//!
//! Validates detection of `vi.mock`, `vi.doMock`, `vi.unmock`, `vi.doUnmock`,
//! `vi.importActual`, and `vi.importMock` calls. Each call with a literal path
//! gives an `ImportAction::Add`.
mod common;

use common::collect_for_test;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, ModuleSpecifier, RootRelativePath};
use soll_facts::custom::traits::{
    AstContext, CollectorContext, CollectorOutput, FactCollector, ImportAction,
};
use soll_facts::custom::vitest_mock::VitestMockCollector;
use soll_parser::types::ImportRecord;

// ---------------------------------------------------------------------------
// Test helpers
// ---------------------------------------------------------------------------

/// Parses TypeScript source and returns an owned `Program` in the given allocator.
fn parse_ts<'a>(allocator: &'a Allocator, source: &'a str) -> oxc_ast::ast::Program<'a> {
    let ret = Parser::new(allocator, source, SourceType::ts()).parse();
    ret.program
}

/// Builds a `CollectorContext` wrapping a parsed program.
fn make_ctx<'a>(
    program: &'a oxc_ast::ast::Program<'a>,
    source: &'a str,
    path: &'a RootRelativePath,
    file_id: FileId,
) -> CollectorContext<'a> {
    CollectorContext {
        ast: AstContext::TypeScript {
            program,
            is_tsx: false,
        },
        source,
        path,
        file_id,
        imports: &[] as &[ImportRecord],
    }
}

fn file_id() -> FileId {
    FileId::new(InternId(0))
}

fn rel_path() -> RootRelativePath {
    RootRelativePath::from_forward_slash("src/app.test.ts")
}

/// Runs the collector over `source` and returns the output.
fn collect(source: &str) -> (CollectorOutput, Interner) {
    let alloc = Allocator::default();
    let program = parse_ts(&alloc, source);
    let path = rel_path();
    let ctx = make_ctx(&program, source, &path, file_id());
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let output = collect_for_test(&VitestMockCollector::new(), &ctx, &mut interner, &mut diag);
    (output, interner)
}

/// Interns a specifier string against the given interner.
fn spec(interner: &mut Interner, s: &str) -> ModuleSpecifier {
    ModuleSpecifier::new(interner.intern(s))
}

// ---------------------------------------------------------------------------
// Basic detection tests
// ---------------------------------------------------------------------------

#[test]
fn vi_mock_produces_add_action() {
    let (output, mut interner) = collect("vi.mock('./utils');");
    assert_eq!(output.import_actions.len(), 1);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./utils")),
        Some(ImportAction::Add { .. })
    ));
}

#[test]
fn vi_do_mock_produces_add_action() {
    let (output, mut interner) = collect("vi.doMock('./helpers');");
    assert_eq!(output.import_actions.len(), 1);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./helpers")),
        Some(ImportAction::Add { .. })
    ));
}

#[test]
fn vi_import_actual_produces_add_action() {
    let (output, mut interner) = collect(r#"const actual = await vi.importActual('./module');"#);
    assert_eq!(output.import_actions.len(), 1);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./module")),
        Some(ImportAction::Add { .. })
    ));
}

#[test]
fn vi_import_mock_produces_add_action() {
    let (output, mut interner) = collect(r#"const mocked = await vi.importMock('./module');"#);
    assert_eq!(output.import_actions.len(), 1);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./module")),
        Some(ImportAction::Add { .. })
    ));
}

// ---------------------------------------------------------------------------
// Unmock tests
// ---------------------------------------------------------------------------

#[test]
fn vi_unmock_after_vi_mock_keeps_the_edge() {
    let source = r#"
vi.mock('./utils');
vi.unmock('./utils');
"#;
    let (output, mut interner) = collect(source);
    assert_eq!(output.import_actions.len(), 1);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./utils")),
        Some(ImportAction::Add { .. })
    ));
}

#[test]
fn vi_do_unmock_after_vi_do_mock_keeps_the_edge() {
    let source = r#"
vi.doMock('./helpers');
vi.doUnmock('./helpers');
"#;
    let (output, mut interner) = collect(source);
    assert_eq!(output.import_actions.len(), 1);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./helpers")),
        Some(ImportAction::Add { .. })
    ));
}

// ---------------------------------------------------------------------------
// importActual tests
// ---------------------------------------------------------------------------

#[test]
fn import_actual_overrides_mock_on_same_specifier() {
    let source = r#"
vi.mock('./module');
const real = await vi.importActual('./module');
"#;
    let (output, mut interner) = collect(source);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./module")),
        Some(ImportAction::Add { .. })
    ));
}

#[test]
fn import_actual_overrides_do_mock_on_same_specifier() {
    let source = r#"
vi.doMock('./module');
const real = await vi.importActual('./module');
"#;
    let (output, mut interner) = collect(source);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./module")),
        Some(ImportAction::Add { .. })
    ));
}

// ---------------------------------------------------------------------------
// Non-vi receiver tests
// ---------------------------------------------------------------------------

#[test]
fn jest_mock_is_ignored() {
    let (output, _) = collect("jest.mock('./utils');");
    assert!(
        output.import_actions.is_empty(),
        "VitestMockCollector must not react to jest.mock calls"
    );
}

#[test]
fn arbitrary_object_mock_is_ignored() {
    let (output, _) = collect("something.mock('./utils');");
    assert!(
        output.import_actions.is_empty(),
        "VitestMockCollector must not react to non-vi mock calls"
    );
}

#[test]
fn vi_fn_and_vi_spy_on_are_ignored() {
    let source = r#"
vi.fn();
vi.spyOn(obj, 'method');
"#;
    let (output, _) = collect(source);
    assert!(
        output.import_actions.is_empty(),
        "vi.fn() and vi.spyOn() must not produce import actions"
    );
}

// ---------------------------------------------------------------------------
// Multiple specifier tests
// ---------------------------------------------------------------------------

#[test]
fn multiple_distinct_mocks_produce_multiple_actions() {
    let source = r#"
vi.mock('./a');
vi.mock('./b');
vi.mock('./c');
"#;
    let (output, mut interner) = collect(source);
    assert_eq!(output.import_actions.len(), 3);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./a")),
        Some(ImportAction::Add { .. })
    ));
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./b")),
        Some(ImportAction::Add { .. })
    ));
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./c")),
        Some(ImportAction::Add { .. })
    ));
}

#[test]
fn mixed_mock_and_unmock_produces_correct_net_actions() {
    let source = r#"
vi.mock('./a');
vi.mock('./b');
vi.unmock('./b');
"#;
    let (output, mut interner) = collect(source);
    assert_eq!(output.import_actions.len(), 2);
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./b")),
        Some(ImportAction::Add { .. })
    ));
    assert!(matches!(
        output.import_actions.get(&spec(&mut interner, "./a")),
        Some(ImportAction::Add { .. })
    ));
}

// ---------------------------------------------------------------------------
// No string literal argument tests
// ---------------------------------------------------------------------------

#[test]
fn vi_mock_without_string_arg_is_ignored() {
    let (output, _) = collect("vi.mock(dynamicVar);");
    assert!(
        output.import_actions.is_empty(),
        "vi.mock with non-string arg must not produce an action"
    );
}

#[test]
fn vi_import_actual_without_string_arg_is_ignored() {
    let (output, _) = collect("vi.importActual(dynamicVar);");
    assert!(
        output.import_actions.is_empty(),
        "vi.importActual with non-string arg must not produce an action"
    );
}

// ---------------------------------------------------------------------------
// Collector metadata tests
// ---------------------------------------------------------------------------

#[test]
fn collector_name_is_vitest_mock() {
    assert_eq!(VitestMockCollector::new().name(), "VitestMock");
}

#[test]
fn collector_applies_to_all_ts_js_languages() {
    use soll_core::category::Language;
    let collector = VitestMockCollector::new();
    let languages = collector.languages();
    assert!(languages.contains(&Language::TypeScript));
    assert!(languages.contains(&Language::TypeScriptReact));
    assert!(languages.contains(&Language::JavaScript));
    assert!(languages.contains(&Language::JavaScriptReact));
}

#[test]
fn collector_has_no_file_filter() {
    // VitestMockCollector must run on all TS/JS files — no file_filter.
    assert!(VitestMockCollector::new().file_filter().is_none());
}

#[test]
fn collector_returns_empty_for_non_typescript_ast() {
    use soll_facts::custom::traits::AstContext;

    let path = rel_path();
    // Supply a non-TypeScript AST context — collector should return empty output.
    // We test indirectly by supplying a JSON context, which the collector
    // must handle by returning CollectorOutput::default().
    let source = r#"{}"#;
    let json_val: serde_json::Value = serde_json::from_str(source).unwrap();
    let ctx = CollectorContext {
        ast: AstContext::Json { value: &json_val },
        source,
        path: &path,
        file_id: file_id(),
        imports: &[] as &[ImportRecord],
    };
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    let output = collect_for_test(&VitestMockCollector::new(), &ctx, &mut interner, &mut diag);
    assert!(output.import_actions.is_empty());
}
