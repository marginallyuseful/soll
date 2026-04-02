use filescope_core::{DiagnosticBag, FileId, InternId, Interner};
use filescope_parser::parse_typescript;

#[test]
fn parser_scaffold_returns_empty_parsed_file() {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(InternId(0));

    let result = parse_typescript(
        "const x = 1;",
        file_id,
        false,
        false,
        &mut interner,
        &mut diagnostics,
    );

    assert_eq!(result.file_id, file_id);
    assert!(result.imports.is_empty());
    assert!(result.exports.is_empty());
    assert!(result.dynamic_imports.is_empty());
    assert!(result.test_cases.is_empty());
}

#[test]
fn parser_scaffold_oxc_parses_typescript() {
    // Verify the oxc parser can handle TypeScript syntax
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(InternId(0));

    let source = "import { foo } from 'bar';";
    let result = parse_typescript(
        source,
        file_id,
        false,
        false,
        &mut interner,
        &mut diagnostics,
    );
    assert!(!diagnostics.has_errors());
    assert_eq!(result.imports.len(), 1);
}
