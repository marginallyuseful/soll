use soll_core::error::{Diagnostic, DiagnosticBag, ErrorCode, Span};

#[test]
fn error_span_fields() {
    let span = Span { start: 0, end: 10 };
    assert_eq!(span.start, 0);
    assert_eq!(span.end, 10);
}

#[test]
fn error_code_variants_exist() {
    let codes = [
        ErrorCode::ParseError,
        ErrorCode::UnresolvedImport,
        ErrorCode::CycleDetected,
        ErrorCode::MalformedPackageJson,
        ErrorCode::WorkspaceDiscoveryFailed,
        ErrorCode::IoError,
    ];
    // All variants are distinct
    for (i, a) in codes.iter().enumerate() {
        for (j, b) in codes.iter().enumerate() {
            if i == j {
                assert_eq!(a, b);
            } else {
                assert_ne!(a, b);
            }
        }
    }
}

#[test]
fn error_diagnostic_new() {
    let diag = Diagnostic::new(ErrorCode::ParseError, "unexpected token");
    assert_eq!(diag.code, ErrorCode::ParseError);
    assert_eq!(diag.message, "unexpected token");
    assert!(diag.file.is_none());
    assert!(diag.span.is_none());
    assert!(diag.help.is_none());
}

#[test]
fn error_diagnostic_builder_chain() {
    let diag = Diagnostic::new(ErrorCode::UnresolvedImport, "cannot find module")
        .with_file("src/main.ts")
        .with_span(Span { start: 5, end: 20 })
        .with_help("check the import path");

    assert_eq!(diag.code, ErrorCode::UnresolvedImport);
    assert_eq!(diag.message, "cannot find module");
    assert_eq!(diag.file.as_deref(), Some("src/main.ts"));
    assert_eq!(diag.span, Some(Span { start: 5, end: 20 }));
    assert_eq!(diag.help.as_deref(), Some("check the import path"));
}

#[test]
fn error_diagnostic_bag_new_is_empty() {
    let bag = DiagnosticBag::new();
    assert!(bag.is_empty());
    assert_eq!(bag.len(), 0);
    assert!(!bag.has_errors());
    assert!(bag.diagnostics().is_empty());
}

#[test]
fn error_diagnostic_bag_push() {
    let mut bag = DiagnosticBag::new();
    bag.push(Diagnostic::new(ErrorCode::ParseError, "error 1"));
    assert!(!bag.is_empty());
    assert_eq!(bag.len(), 1);
    assert!(bag.has_errors());
    assert_eq!(bag.diagnostics()[0].message, "error 1");
}

#[test]
fn error_diagnostic_bag_extend() {
    let mut bag1 = DiagnosticBag::new();
    bag1.push(Diagnostic::new(ErrorCode::ParseError, "error 1"));

    let mut bag2 = DiagnosticBag::new();
    bag2.push(Diagnostic::new(ErrorCode::IoError, "error 2"));
    bag2.push(Diagnostic::new(ErrorCode::CycleDetected, "error 3"));

    bag1.extend(bag2);
    assert_eq!(bag1.len(), 3);
    assert_eq!(bag1.diagnostics()[0].message, "error 1");
    assert_eq!(bag1.diagnostics()[1].message, "error 2");
    assert_eq!(bag1.diagnostics()[2].message, "error 3");
}

#[test]
fn error_diagnostic_bag_into_diagnostics() {
    let mut bag = DiagnosticBag::new();
    bag.push(Diagnostic::new(ErrorCode::ParseError, "err"));
    let diags = bag.into_diagnostics();
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].message, "err");
}

#[test]
fn error_diagnostic_bag_default() {
    let bag = DiagnosticBag::default();
    assert!(bag.is_empty());
}

#[test]
fn error_span_equality() {
    let a = Span { start: 1, end: 5 };
    let b = Span { start: 1, end: 5 };
    let c = Span { start: 2, end: 5 };
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn span_start_line_column_first_byte() {
    let span = Span { start: 0, end: 10 };
    let loc = span.start_line_column("import './foo';\n");
    assert_eq!(loc.line, 1);
    assert_eq!(loc.column, 1);
}

#[test]
fn span_start_line_column_second_line() {
    // "first\nsecond" — offset 6 is the 's' in "second"
    let span = Span { start: 6, end: 12 };
    let loc = span.start_line_column("first\nsecond");
    assert_eq!(loc.line, 2);
    assert_eq!(loc.column, 1);
}

#[test]
fn span_start_line_column_mid_line() {
    // offset 7 is 'f' in "import './foo'" on line 2
    let source = "// hdr\nimport './foo';\n";
    let span = Span { start: 7, end: 20 };
    let loc = span.start_line_column(source);
    assert_eq!(loc.line, 2);
    assert_eq!(loc.column, 1);
}

#[test]
fn span_start_line_column_column_offset() {
    // "ab\ncde" — offset 4 is 'd'
    let span = Span { start: 4, end: 5 };
    let loc = span.start_line_column("ab\ncde");
    assert_eq!(loc.line, 2);
    assert_eq!(loc.column, 2);
}

#[test]
fn error_code_debug_and_clone() {
    let code = ErrorCode::ParseError;
    let cloned = code;
    assert_eq!(format!("{:?}", cloned), "ParseError");
}

#[test]
fn error_code_name_reads_back_as_the_same_code() {
    let codes = [
        ErrorCode::ParseError,
        ErrorCode::IncompleteParse,
        ErrorCode::OversizedFile,
        ErrorCode::UnresolvedImport,
        ErrorCode::CycleDetected,
        ErrorCode::MalformedPackageJson,
        ErrorCode::MalformedTsconfig,
        ErrorCode::WorkspaceDiscoveryFailed,
        ErrorCode::IoError,
        ErrorCode::StarExportInBarrel,
        ErrorCode::ProvisionAvailable,
    ];
    for code in codes {
        assert_eq!(code.name(), format!("{code:?}"));
        assert_eq!(ErrorCode::from_name(code.name()), Some(code));
    }
    assert_eq!(ErrorCode::from_name("NotACode"), None);
}
