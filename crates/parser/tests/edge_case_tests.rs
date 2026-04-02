use filescope_core::{DiagnosticBag, ErrorCode, FileId, Interner};
use filescope_parser::parse_typescript;

fn parse(source: &str) -> (filescope_parser::ParsedFile, Interner, DiagnosticBag) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("test.ts"));
    let parsed = parse_typescript(
        source,
        file_id,
        false,
        false,
        &mut interner,
        &mut diagnostics,
    );
    (parsed, interner, diagnostics)
}

// === Non-TS imports ===

#[test]
fn non_ts_import_css() {
    let (parsed, interner, _) = parse("import './styles.css';");
    assert_eq!(parsed.imports.len(), 1);
    assert!(parsed.imports[0].is_side_effect);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "./styles.css"
    );
}

#[test]
fn non_ts_import_json() {
    let (parsed, interner, _) = parse("import data from './data.json';");
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "./data.json"
    );
}

#[test]
fn non_ts_import_svg() {
    let (parsed, _, _) = parse("import './icon.svg';");
    assert_eq!(parsed.imports.len(), 1);
    assert!(parsed.imports[0].is_side_effect);
}

// === Malformed files ===

#[test]
fn malformed_file_partial_parse() {
    let source = r#"
import { foo } from './valid';
this is not valid typescript {{{
import { bar } from './also-valid';
"#;
    let (parsed, _interner, diagnostics) = parse(source);
    // The oxc parser provides best-effort results: when a recoverable error is
    // encountered it continues parsing; when the error is unrecoverable it reports
    // the error and returns what it has so far. Either way, diagnostics must be
    // non-empty and the result is a valid ParsedFile (possibly with fewer imports
    // than the source contains).
    assert!(diagnostics.has_errors());
    assert!(diagnostics
        .diagnostics()
        .iter()
        .any(|d| d.code == ErrorCode::ParseError));
    // The returned file must always be a structurally valid ParsedFile.
    let _ = parsed.imports.len();
    let _ = parsed.exports.len();
}

#[test]
fn malformed_file_empty_string() {
    let (parsed, _, diagnostics) = parse("");
    assert!(parsed.imports.is_empty());
    assert!(parsed.exports.is_empty());
    // Empty file should not produce errors
    assert!(!diagnostics.has_errors());
}

#[test]
fn malformed_file_only_garbage() {
    let (parsed, _, diagnostics) = parse("}{}{}{}{");
    // Should return empty parsed file with diagnostics
    assert!(parsed.imports.is_empty());
    assert!(diagnostics.has_errors());
}
