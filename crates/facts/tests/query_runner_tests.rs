//! Integration tests for the tree-sitter query runner.
//!
//! These tests verify that `QueryRunner` correctly compiles S-expression queries
//! and executes them against TypeScript source, returning structured captures with
//! accurate text and span information.

use filescope_core::Language;
use filescope_facts::custom::query_runner::{QueryCapture, QueryRunner};

// ---------------------------------------------------------------------------
// Construction / compilation
// ---------------------------------------------------------------------------

#[test]
fn query_runner_new_valid_query_compiles_successfully() {
    let result = QueryRunner::new("(identifier) @name", Language::TypeScript);
    assert!(result.is_ok(), "expected Ok, got: {:?}", result.err());
}

#[test]
fn query_runner_new_tsx_language_compiles_successfully() {
    let result = QueryRunner::new("(identifier) @name", Language::TypeScriptReact);
    assert!(result.is_ok());
}

#[test]
fn query_runner_new_javascript_language_compiles_successfully() {
    let result = QueryRunner::new("(identifier) @name", Language::JavaScript);
    assert!(result.is_ok());
}

#[test]
fn query_runner_new_invalid_query_returns_err() {
    let result = QueryRunner::new("(((invalid query syntax", Language::TypeScript);
    assert!(result.is_err(), "expected Err for malformed query");
}

#[test]
fn query_runner_new_rust_language_returns_err() {
    let result = QueryRunner::new("(identifier) @name", Language::Rust);
    assert!(result.is_err());
    let msg = result.unwrap_err();
    assert!(
        msg.to_lowercase().contains("unsupported") || msg.to_lowercase().contains("rust"),
        "error message should mention unsupported/rust, got: {msg}"
    );
}

// ---------------------------------------------------------------------------
// Execution
// ---------------------------------------------------------------------------

#[test]
fn query_runner_run_empty_source_returns_empty_vec() {
    let runner = QueryRunner::new("(identifier) @name", Language::TypeScript).unwrap();
    let captures = runner.run(b"");
    assert!(captures.is_empty());
}

#[test]
fn query_runner_run_captures_identifiers_in_typescript() {
    let runner = QueryRunner::new("(identifier) @name", Language::TypeScript).unwrap();
    let source = b"const x = 1;";
    let captures = runner.run(source);
    assert!(!captures.is_empty());
    let names: Vec<&str> = captures.iter().map(|c| c.text.as_str()).collect();
    assert!(
        names.contains(&"x"),
        "expected 'x' in captures, got: {names:?}"
    );
}

#[test]
fn query_runner_run_capture_name_matches_pattern() {
    let runner = QueryRunner::new("(identifier) @my_capture", Language::TypeScript).unwrap();
    let captures = runner.run(b"const y = 2;");
    for cap in &captures {
        assert_eq!(cap.capture_name, "my_capture");
    }
}

#[test]
fn query_runner_run_captures_have_correct_span_positions() {
    let runner = QueryRunner::new("(identifier) @name", Language::TypeScript).unwrap();
    let source = b"const x = 1;";
    let captures = runner.run(source);
    let x_cap = captures
        .iter()
        .find(|c| c.text == "x")
        .expect("should have captured 'x'");
    assert_eq!(x_cap.span.start, 6);
    assert_eq!(x_cap.span.end, 7);
}

#[test]
fn query_runner_run_import_specifier_query_extracts_source() {
    let query = r#"(import_statement source: (string) @specifier)"#;
    let runner = QueryRunner::new(query, Language::TypeScript).unwrap();
    let source = b"import { foo } from './bar';";
    let captures = runner.run(source);
    assert_eq!(captures.len(), 1);
    assert_eq!(captures[0].capture_name, "specifier");
    assert!(captures[0].text.contains("bar"));
}

#[test]
fn query_runner_run_multiple_imports_captures_all_specifiers() {
    let query = r#"(import_statement source: (string) @specifier)"#;
    let runner = QueryRunner::new(query, Language::TypeScript).unwrap();
    let source = b"import a from './a';\nimport b from './b';";
    let captures = runner.run(source);
    assert_eq!(captures.len(), 2);
    assert!(captures.iter().any(|c| c.text.contains('a')));
    assert!(captures.iter().any(|c| c.text.contains('b')));
}

#[test]
fn query_capture_implements_debug_and_clone() {
    let cap = QueryCapture {
        capture_name: "test".to_string(),
        text: "x".to_string(),
        span: filescope_core::Span { start: 0, end: 1 },
    };
    let _cloned = cap.clone();
    let _debug = format!("{cap:?}");
}
