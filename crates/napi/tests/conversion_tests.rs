use filescope_core::{Diagnostic, DiagnosticBag, ErrorCode};
use filescope_napi::conversions::{diagnostics_to_js, JsAffectedFile, JsDiagnostic, JsGraphResult};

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
fn napi_conversion_js_affected_file_equality() {
    let a = JsAffectedFile {
        path: "src/app.ts".to_string(),
        annotations: vec![],
    };
    let b = JsAffectedFile {
        path: "src/app.ts".to_string(),
        annotations: vec![],
    };
    assert_eq!(a, b);
}

#[test]
fn napi_conversion_js_graph_result_fields() {
    let result = JsGraphResult {
        file_count: 42,
        edge_count: 100,
        diagnostics: vec![],
    };

    assert_eq!(result.file_count, 42);
    assert_eq!(result.edge_count, 100);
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
