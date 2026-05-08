use soll_core::{Diagnostic, DiagnosticBag, ErrorCode};
use soll_napi::conversions::{diagnostics_to_js, JsAffectedFile, JsDiagnostic, JsGraphResult};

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

use soll_napi::conversions::{
    JsExportRecord, JsExternalImport, JsFileEntry, JsImportEdge, JsSymbolFlow,
};

#[test]
fn js_symbol_flow_named_constructs() {
    let f = JsSymbolFlow {
        kind: "named".to_string(),
        names: Some(vec!["A".to_string(), "B".to_string()]),
    };
    assert_eq!(f.kind, "named");
    assert_eq!(f.names.as_ref().unwrap().len(), 2);
}

#[test]
fn js_symbol_flow_wildcard_constructs() {
    let f = JsSymbolFlow {
        kind: "wildcard".to_string(),
        names: None,
    };
    assert_eq!(f.kind, "wildcard");
    assert!(f.names.is_none());
}

#[test]
fn js_file_entry_constructs_with_all_fields() {
    let entry = JsFileEntry {
        path: "src/a.ts".to_string(),
        annotations: std::collections::HashMap::new(),
        exports: vec![],
        imports: vec![JsImportEdge {
            to: "src/b.ts".to_string(),
            raw_specifier: Some("./b".to_string()),
            kind: "resolved".to_string(),
            is_type_only: false,
            symbols: None,
        }],
        external_imports: vec![JsExternalImport {
            package: "react".to_string(),
            raw_specifier: None,
        }],
    };
    assert_eq!(entry.path, "src/a.ts");
    assert_eq!(entry.imports[0].to, "src/b.ts");
    assert_eq!(entry.external_imports[0].package, "react");
}

#[test]
fn js_export_record_constructs() {
    let e = JsExportRecord {
        kind: "named".to_string(),
        names: vec!["foo".to_string()],
        source: None,
        is_type_only: false,
    };
    assert_eq!(e.kind, "named");
}
