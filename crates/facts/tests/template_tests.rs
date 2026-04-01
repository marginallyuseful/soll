//! Tests for built-in query templates.
//!
//! Verifies that [`BuiltinTemplate`] provides correct metadata and that each
//! template's query source is syntactically valid and captures the expected
//! specifier text from representative code snippets.

use filescope_core::Language;
use filescope_facts::custom::query_runner::QueryRunner;
use filescope_facts::custom::templates::BuiltinTemplate;

// ---------------------------------------------------------------------------
// Metadata tests
// ---------------------------------------------------------------------------

#[test]
fn all_returns_three_templates() {
    // The built-in set must contain exactly the three templates planned for
    // FACT-007: JestMock, DynamicRequire, ReactLazy.
    assert_eq!(
        BuiltinTemplate::all().len(),
        3,
        "expected exactly 3 built-in templates"
    );
}

#[test]
fn all_templates_target_typescript() {
    // All three templates currently target the TypeScript family. Rust is not
    // yet supported by QueryRunner, so non-TS languages would fail at runtime.
    for template in BuiltinTemplate::all() {
        let lang = template.language();
        assert!(
            matches!(
                lang,
                Language::TypeScript
                    | Language::TypeScriptReact
                    | Language::JavaScript
                    | Language::JavaScriptReact
            ),
            "template {:?} targets unsupported language {:?}",
            template,
            lang
        );
    }
}

#[test]
fn all_templates_are_the_three_variants() {
    // Verify that the three expected variants are present (order-independent).
    let templates: Vec<BuiltinTemplate> = BuiltinTemplate::all().to_vec();
    assert!(
        templates.contains(&BuiltinTemplate::JestMock),
        "missing JestMock"
    );
    assert!(
        templates.contains(&BuiltinTemplate::DynamicRequire),
        "missing DynamicRequire"
    );
    assert!(
        templates.contains(&BuiltinTemplate::ReactLazy),
        "missing ReactLazy"
    );
}

// ---------------------------------------------------------------------------
// Query syntax validation
// ---------------------------------------------------------------------------

#[test]
fn jest_mock_template_query_compiles() {
    // A query must compile without error before it can be run. This catches
    // S-expression typos at test time rather than at extraction time.
    let result = QueryRunner::new(
        BuiltinTemplate::JestMock.query_source(),
        BuiltinTemplate::JestMock.language(),
    );
    assert!(
        result.is_ok(),
        "JestMock query failed to compile: {:?}",
        result.err()
    );
}

#[test]
fn dynamic_require_template_query_compiles() {
    let result = QueryRunner::new(
        BuiltinTemplate::DynamicRequire.query_source(),
        BuiltinTemplate::DynamicRequire.language(),
    );
    assert!(
        result.is_ok(),
        "DynamicRequire query failed to compile: {:?}",
        result.err()
    );
}

#[test]
fn react_lazy_template_query_compiles() {
    let result = QueryRunner::new(
        BuiltinTemplate::ReactLazy.query_source(),
        BuiltinTemplate::ReactLazy.language(),
    );
    assert!(
        result.is_ok(),
        "ReactLazy query failed to compile: {:?}",
        result.err()
    );
}

// ---------------------------------------------------------------------------
// Capture correctness
// ---------------------------------------------------------------------------

#[test]
fn jest_mock_template_captures_specifier_from_jest_mock_call() {
    // The JestMock template must extract the module specifier from a
    // `jest.mock('./foo')` call so the graph builder can treat it as a
    // dependency edge.
    let runner = QueryRunner::new(
        BuiltinTemplate::JestMock.query_source(),
        BuiltinTemplate::JestMock.language(),
    )
    .expect("JestMock query must compile");

    let source = b"jest.mock('./foo');";
    let captures = runner.run(source);

    let specifier = captures.iter().find(|c| c.capture_name == "specifier");
    assert!(specifier.is_some(), "expected @specifier capture");
    // tree-sitter string nodes include the surrounding quotes.
    assert_eq!(
        specifier.unwrap().text,
        "'./foo'",
        "specifier text must include quotes"
    );
}

#[test]
fn jest_mock_template_captures_specifier_from_parent_dir_path() {
    // Relative imports with `../` prefix must also be captured.
    let runner = QueryRunner::new(
        BuiltinTemplate::JestMock.query_source(),
        BuiltinTemplate::JestMock.language(),
    )
    .expect("JestMock query must compile");

    let source = b"jest.mock('../bar');";
    let captures = runner.run(source);

    let specifier = captures.iter().find(|c| c.capture_name == "specifier");
    assert!(
        specifier.is_some(),
        "expected @specifier capture for ../bar"
    );
    assert_eq!(specifier.unwrap().text, "'../bar'");
}

#[test]
fn dynamic_require_template_captures_specifier() {
    // The DynamicRequire template must extract the argument of a `require()`
    // call so CJS dynamic dependencies are visible in the graph.
    let runner = QueryRunner::new(
        BuiltinTemplate::DynamicRequire.query_source(),
        BuiltinTemplate::DynamicRequire.language(),
    )
    .expect("DynamicRequire query must compile");

    let source = b"const x = require('./bar');";
    let captures = runner.run(source);

    let specifier = captures.iter().find(|c| c.capture_name == "specifier");
    assert!(specifier.is_some(), "expected @specifier capture");
    assert_eq!(specifier.unwrap().text, "'./bar'");
}

#[test]
fn react_lazy_template_captures_specifier_from_dynamic_import() {
    // The ReactLazy template targets the `import()` expression inside the lazy
    // callback, not the outer `React.lazy(…)` call. This is what carries the
    // actual module path.
    let runner = QueryRunner::new(
        BuiltinTemplate::ReactLazy.query_source(),
        BuiltinTemplate::ReactLazy.language(),
    )
    .expect("ReactLazy query must compile");

    let source = b"const C = React.lazy(() => import('./baz'));";
    let captures = runner.run(source);

    let specifier = captures.iter().find(|c| c.capture_name == "specifier");
    assert!(specifier.is_some(), "expected @specifier capture");
    assert_eq!(specifier.unwrap().text, "'./baz'");
}

#[test]
fn react_lazy_template_captures_specifier_from_bare_lazy_call() {
    // Both `React.lazy(…)` and bare `lazy(…)` patterns must be detected
    // because projects that import lazy from 'react' directly use the latter.
    let runner = QueryRunner::new(
        BuiltinTemplate::ReactLazy.query_source(),
        BuiltinTemplate::ReactLazy.language(),
    )
    .expect("ReactLazy query must compile");

    let source = b"const C = lazy(() => import('./qux'));";
    let captures = runner.run(source);

    let specifier = captures.iter().find(|c| c.capture_name == "specifier");
    assert!(
        specifier.is_some(),
        "expected @specifier capture for bare lazy"
    );
    assert_eq!(specifier.unwrap().text, "'./qux'");
}

#[test]
fn jest_mock_template_does_not_match_non_jest_calls() {
    // A plain function call like `foo.mock('./x')` must not be captured by the
    // JestMock template, which requires the object to be named `jest`.
    let runner = QueryRunner::new(
        BuiltinTemplate::JestMock.query_source(),
        BuiltinTemplate::JestMock.language(),
    )
    .expect("JestMock query must compile");

    let source = b"foo.mock('./x');";
    let captures = runner.run(source);

    assert!(
        captures.is_empty(),
        "JestMock must not match foo.mock() calls"
    );
}
