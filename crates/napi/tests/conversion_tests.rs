use filescope_core::{Diagnostic, DiagnosticBag, ErrorCode};
use filescope_napi::conversions::{
    diagnostics_to_js, test_case_kind_to_string, JsAffectedFile, JsAffectedTestCase, JsDiagnostic,
    JsGraphResult,
};
use filescope_parser::types::TestCaseKind;

#[test]
fn napi_conversion_diagnostic_from_core() {
    let diag = Diagnostic::new(ErrorCode::UnresolvedImport, "cannot resolve './foo'")
        .with_file("src/app.ts")
        .with_help("check your imports");

    let js: JsDiagnostic = JsDiagnostic::from(&diag);

    assert_eq!(js.code, "UnresolvedImport");
    assert_eq!(js.message, "cannot resolve './foo'");
    assert_eq!(js.file, Some("src/app.ts".to_string()));
    assert_eq!(js.help, Some("check your imports".to_string()));
}

#[test]
fn napi_conversion_diagnostic_without_optional_fields() {
    let diag = Diagnostic::new(ErrorCode::ParseError, "syntax error");

    let js: JsDiagnostic = JsDiagnostic::from(&diag);

    assert_eq!(js.code, "ParseError");
    assert!(js.file.is_none());
    assert!(js.help.is_none());
}

#[test]
fn napi_conversion_diagnostic_bag_to_js() {
    let mut bag = DiagnosticBag::new();
    bag.push(Diagnostic::new(ErrorCode::ParseError, "error 1"));
    bag.push(Diagnostic::new(ErrorCode::CycleDetected, "error 2"));

    let js_diags = diagnostics_to_js(&bag);

    assert_eq!(js_diags.len(), 2);
    assert_eq!(js_diags[0].code, "ParseError");
    assert_eq!(js_diags[1].code, "CycleDetected");
}

#[test]
fn napi_conversion_empty_diagnostic_bag() {
    let bag = DiagnosticBag::new();
    let js_diags = diagnostics_to_js(&bag);
    assert!(js_diags.is_empty());
}

#[test]
fn napi_conversion_test_case_kind_describe() {
    assert_eq!(test_case_kind_to_string(TestCaseKind::Describe), "describe");
}

#[test]
fn napi_conversion_test_case_kind_it() {
    assert_eq!(test_case_kind_to_string(TestCaseKind::It), "it");
}

#[test]
fn napi_conversion_test_case_kind_test() {
    assert_eq!(test_case_kind_to_string(TestCaseKind::Test), "test");
}

#[test]
fn napi_conversion_js_affected_file_equality() {
    let a = JsAffectedFile {
        path: "src/app.ts".to_string(),
        is_test_file: false,
    };
    let b = JsAffectedFile {
        path: "src/app.ts".to_string(),
        is_test_file: false,
    };
    assert_eq!(a, b);
}

#[test]
fn napi_conversion_js_affected_test_case_fields() {
    let tc = JsAffectedTestCase {
        file_path: "src/app.test.ts".to_string(),
        test_name: "formats correctly".to_string(),
        kind: "test".to_string(),
        affected_symbols: vec!["format".to_string(), "parse".to_string()],
    };

    assert_eq!(tc.file_path, "src/app.test.ts");
    assert_eq!(tc.test_name, "formats correctly");
    assert_eq!(tc.kind, "test");
    assert_eq!(tc.affected_symbols.len(), 2);
}

#[test]
fn napi_conversion_js_graph_result_fields() {
    let result = JsGraphResult {
        file_count: 42,
        edge_count: 100,
        test_file_count: 5,
        diagnostics: vec![],
    };

    assert_eq!(result.file_count, 42);
    assert_eq!(result.edge_count, 100);
    assert_eq!(result.test_file_count, 5);
    assert!(result.diagnostics.is_empty());
}

#[test]
fn napi_conversion_all_error_codes_format() {
    let codes = vec![
        ErrorCode::ParseError,
        ErrorCode::UnresolvedImport,
        ErrorCode::CycleDetected,
        ErrorCode::MalformedPackageJson,
        ErrorCode::WorkspaceDiscoveryFailed,
        ErrorCode::IoError,
    ];

    for code in codes {
        let diag = Diagnostic::new(code, "test");
        let js = JsDiagnostic::from(&diag);
        // Code should be a non-empty string
        assert!(!js.code.is_empty());
    }
}
