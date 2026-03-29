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
fn parser_scaffold_tree_sitter_typescript_loads() {
    // Verify tree-sitter-typescript grammar can be loaded
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into())
        .expect("failed to load TypeScript grammar");

    let source = "import { foo } from 'bar';";
    let tree = parser.parse(source, None).expect("failed to parse");
    let root = tree.root_node();
    assert!(!root.has_error());
    assert!(root.child_count() > 0);
}
