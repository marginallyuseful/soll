//! Tests for `VitestInSourceCollector`.
//!
//! Validates detection of:
//! - `import.meta.vitest` references anywhere in the AST
//! - `@vitest-environment` directives in leading comments (before first statement)
//!
//! Both annotations are independent — a file may have either, both, or neither.
mod common;

use common::collect_for_test;
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;
use soll_core::{DiagnosticBag, FileId, InternId, Interner, RootRelativePath};
use soll_facts::custom::traits::{AstContext, CollectorContext, CollectorOutput, FactCollector};
use soll_facts::custom::vitest_in_source::{
    VitestInSourceCollector, VITEST_ENVIRONMENT, VITEST_IN_SOURCE,
};
use soll_parser::types::ImportRecord;

// ---------------------------------------------------------------------------
// Test helpers
// ---------------------------------------------------------------------------

/// Parses TypeScript source and returns a `Program` in the given allocator.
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
    RootRelativePath::from_forward_slash("src/app.ts")
}

/// Runs the `VitestInSourceCollector` over `source` and returns the output.
fn collect(source: &str) -> CollectorOutput {
    let alloc = Allocator::default();
    let program = parse_ts(&alloc, source);
    let path = rel_path();
    let ctx = make_ctx(&program, source, &path, file_id());
    let mut interner = Interner::new();
    let mut diag = DiagnosticBag::new();
    collect_for_test(
        &VitestInSourceCollector::new(),
        &ctx,
        &mut interner,
        &mut diag,
    )
}

/// Retrieves the `vitest_in_source` annotation as a `bool`.
fn ann_in_source(output: &CollectorOutput) -> Option<bool> {
    output.annotations.get(&VITEST_IN_SOURCE)
}

/// Retrieves the `vitest_environment` annotation as a `String`.
fn ann_environment(output: &CollectorOutput) -> Option<String> {
    output.annotations.get(&VITEST_ENVIRONMENT)
}

// ---------------------------------------------------------------------------
// import.meta.vitest detection tests
// ---------------------------------------------------------------------------

#[test]
fn import_meta_vitest_in_if_block_sets_annotation() {
    // Canonical in-source test pattern used in Vitest docs.
    let source = r#"
export function add(a: number, b: number) { return a + b; }

if (import.meta.vitest) {
  const { test, expect } = import.meta.vitest;
  test('add', () => expect(add(1, 2)).toBe(3));
}
"#;
    let output = collect(source);
    assert_eq!(
        ann_in_source(&output),
        Some(true),
        "import.meta.vitest in if condition must set vitest_in_source annotation"
    );
}

#[test]
fn import_meta_vitest_as_bare_expression_sets_annotation() {
    // Less common but valid: reference in an expression statement.
    let source = "import.meta.vitest;";
    let output = collect(source);
    assert_eq!(
        ann_in_source(&output),
        Some(true),
        "bare import.meta.vitest expression must set vitest_in_source annotation"
    );
}

#[test]
fn no_import_meta_vitest_produces_no_annotation() {
    // File with imports and regular code but no vitest reference.
    let source = r#"
import { something } from './mod';
export const x = something();
"#;
    let output = collect(source);
    assert_eq!(
        ann_in_source(&output),
        None,
        "file without import.meta.vitest must not produce vitest_in_source annotation"
    );
}

#[test]
fn import_meta_hot_does_not_set_in_source_annotation() {
    // import.meta.hot is Vite's HMR API, not vitest.
    let source = r#"
if (import.meta.hot) {
  import.meta.hot.accept();
}
"#;
    let output = collect(source);
    assert_eq!(
        ann_in_source(&output),
        None,
        "import.meta.hot must not trigger vitest_in_source annotation"
    );
}

#[test]
fn import_meta_vitest_inside_variable_declaration_sets_annotation() {
    // Accessed via destructuring inside a variable init.
    let source = "const { test, expect } = import.meta.vitest;";
    let output = collect(source);
    assert_eq!(
        ann_in_source(&output),
        Some(true),
        "import.meta.vitest in variable initializer must set annotation"
    );
}

#[test]
fn import_meta_vitest_nested_in_logical_expression_sets_annotation() {
    // Seen in real Vitest in-source patterns guarding with &&.
    let source = "const v = import.meta.vitest && import.meta.vitest.test;";
    let output = collect(source);
    assert_eq!(
        ann_in_source(&output),
        Some(true),
        "import.meta.vitest in logical expression must set annotation"
    );
}

// ---------------------------------------------------------------------------
// @vitest-environment detection tests
// ---------------------------------------------------------------------------

#[test]
fn line_comment_vitest_environment_jsdom_sets_annotation() {
    let source = r#"// @vitest-environment jsdom
export const x = 1;
"#;
    let output = collect(source);
    assert_eq!(
        ann_environment(&output),
        Some("jsdom".to_owned()),
        "line comment @vitest-environment must set vitest_environment annotation"
    );
}

#[test]
fn block_comment_vitest_environment_happy_dom_sets_annotation() {
    let source = r#"/** @vitest-environment happy-dom */
export const x = 1;
"#;
    let output = collect(source);
    assert_eq!(
        ann_environment(&output),
        Some("happy-dom".to_owned()),
        "block comment @vitest-environment must set vitest_environment annotation"
    );
}

#[test]
fn no_vitest_environment_directive_produces_no_annotation() {
    let source = r#"// just a regular comment
export const x = 1;
"#;
    let output = collect(source);
    assert_eq!(
        ann_environment(&output),
        None,
        "comment without @vitest-environment must not produce environment annotation"
    );
}

#[test]
fn vitest_environment_after_code_is_not_detected() {
    // The directive must appear BEFORE the first statement to be valid.
    let source = r#"export const x = 1;
// @vitest-environment jsdom
"#;
    let output = collect(source);
    assert_eq!(
        ann_environment(&output),
        None,
        "@vitest-environment in a comment after code must not be detected"
    );
}

#[test]
fn regular_comment_without_directive_produces_no_annotation() {
    let source = r#"// This file exports math utilities.
export const PI = 3.14;
"#;
    let output = collect(source);
    assert_eq!(
        ann_environment(&output),
        None,
        "regular leading comment must not produce vitest_environment annotation"
    );
}

// ---------------------------------------------------------------------------
// Both annotations simultaneously
// ---------------------------------------------------------------------------

#[test]
fn both_annotations_present_simultaneously() {
    // A file that both has in-source tests and declares its environment.
    let source = r#"// @vitest-environment jsdom
export function greet(name: string) { return `Hello, ${name}`; }

if (import.meta.vitest) {
  const { test, expect } = import.meta.vitest;
  test('greet', () => expect(greet('World')).toBe('Hello, World'));
}
"#;
    let output = collect(source);
    assert_eq!(
        ann_in_source(&output),
        Some(true),
        "vitest_in_source must be set when import.meta.vitest is present"
    );
    assert_eq!(
        ann_environment(&output),
        Some("jsdom".to_owned()),
        "vitest_environment must be set when @vitest-environment directive is present"
    );
}

// ---------------------------------------------------------------------------
// Collector metadata tests
// ---------------------------------------------------------------------------

#[test]
fn collector_name_is_vitest_in_source() {
    assert_eq!(VitestInSourceCollector::new().name(), "VitestInSource");
}

#[test]
fn collector_applies_to_all_ts_js_languages() {
    use soll_core::category::Language;
    let collector = VitestInSourceCollector::new();
    let languages = collector.languages();
    assert!(languages.contains(&Language::TypeScript));
    assert!(languages.contains(&Language::TypeScriptReact));
    assert!(languages.contains(&Language::JavaScript));
    assert!(languages.contains(&Language::JavaScriptReact));
}

#[test]
fn collector_has_no_file_filter() {
    // VitestInSourceCollector must run on all TS/JS files — no file_filter.
    assert!(VitestInSourceCollector::new().file_filter().is_none());
}

#[test]
fn collector_returns_empty_for_non_typescript_ast() {
    use soll_facts::custom::traits::AstContext;

    let path = rel_path();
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
    let output = collect_for_test(
        &VitestInSourceCollector::new(),
        &ctx,
        &mut interner,
        &mut diag,
    );
    assert!(
        output.annotations.is_empty(),
        "non-TypeScript AST must produce no annotations"
    );
    assert!(
        output.import_actions.is_empty(),
        "non-TypeScript AST must produce no import actions"
    );
}
