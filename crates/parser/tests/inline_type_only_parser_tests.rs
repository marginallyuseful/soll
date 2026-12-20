use soll_core::{DiagnosticBag, FileId, Interner};
use soll_parser::ts_parser::parse_typescript;

fn marked_starts(source: &str) -> (Vec<u32>, soll_parser::ParsedFile) {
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
    let starts = parsed
        .imports
        .iter()
        .filter(|i| i.all_specifiers_type)
        .map(|i| i.span.start)
        .chain(
            parsed
                .exports
                .iter()
                .filter(|e| e.all_specifiers_type)
                .map(|e| e.span.start),
        )
        .collect();
    (starts, parsed)
}

#[test]
fn inline_type_only_parser_all_type_specifiers_are_marked() {
    let source = "import { type A, type B as C } from './a';\nexport { type D } from './d';\n";
    let (starts, parsed) = marked_starts(source);
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[0], parsed.imports[0].span.start);
    assert_eq!(starts[1], parsed.exports[0].span.start);
    assert!(!parsed.imports[0].is_type_only);
    assert_eq!(parsed.imports[0].names.len(), 2);
}

#[test]
fn inline_type_only_parser_mixed_statements_are_not_marked() {
    let source = "import { v, type A } from './a';\nimport D, { type B } from './b';\nexport { w, type E } from './e';\nimport { type } from './t';\n";
    let (starts, _) = marked_starts(source);
    assert!(starts.is_empty(), "marked: {starts:?}");
}

#[test]
fn inline_type_only_parser_explicit_type_statements_are_not_marked() {
    let source = "import type { A } from './a';\nexport type { B } from './b';\nimport { A as X } from './c';\nimport {} from './d';\n";
    let (starts, parsed) = marked_starts(source);
    assert!(starts.is_empty(), "marked: {starts:?}");
    assert!(parsed.imports[0].is_type_only);
}

#[test]
fn inline_type_only_parser_type_modifier_is_not_a_symbol() {
    let (_, parsed) = marked_starts("import { v, type A } from './a';");
    assert_eq!(parsed.imports[0].names.len(), 2);
}
