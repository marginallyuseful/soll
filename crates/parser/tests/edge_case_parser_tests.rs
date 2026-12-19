//! Edge case tests for the lightweight parser (LPARSE-007).
//!
//! Tests hashbang handling, decorator skipping, error recovery, and
//! non-TS import specifiers (CSS, JSON, SVG).

use soll_core::{DiagnosticBag, FileId, Interner};
use soll_parser::ts_parser::parse_typescript;
use soll_parser::types::ExportKind;

fn parse(source: &str) -> (soll_parser::ParsedFile, Interner) {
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
    (parsed, interner)
}

// ── Hashbang ─────────────────────────────────────────────────────────────────

#[test]
fn parser_edge_cases_hashbang_before_imports() {
    let source = "#!/usr/bin/env node\nimport { foo } from './mod';";
    let (parsed, interner) = parse(source);
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(parsed.imports[0].specifier.resolve(&interner), "./mod");
}

#[test]
fn parser_edge_cases_hashbang_only() {
    let source = "#!/usr/bin/env node\n";
    let (parsed, _) = parse(source);
    assert!(parsed.imports.is_empty());
    assert!(parsed.exports.is_empty());
}

fn import_specifiers(source: &str) -> Vec<String> {
    let (parsed, interner) = parse(source);
    parsed
        .imports
        .iter()
        .map(|import| import.specifier.resolve(&interner).to_string())
        .collect()
}

fn export_sources(source: &str) -> Vec<String> {
    let (parsed, interner) = parse(source);
    parsed
        .exports
        .iter()
        .filter_map(|export| match export.kind {
            ExportKind::ReExportNamed { source }
            | ExportKind::ReExportWildcard { source }
            | ExportKind::ReExportNamespace { source, .. } => {
                Some(source.resolve(&interner).to_string())
            }
            ExportKind::Named | ExportKind::Default => None,
        })
        .collect()
}

fn span_text(source: &str, span: soll_core::Span) -> &str {
    &source[span.start as usize..span.end as usize]
}

#[test]
fn parser_edge_cases_hashbang_spans_are_offsets_in_the_full_source() {
    let source =
        "#!/usr/bin/env node\nimport { foo } from './mod';\nexport * from './all';\nexport const one = 1;\n";
    let (parsed, _) = parse(source);

    assert_eq!(
        span_text(source, parsed.imports[0].span),
        "import { foo } from './mod'"
    );
    assert_eq!(
        span_text(source, parsed.exports[0].span),
        "export * from './all'"
    );
    assert_eq!(
        span_text(source, parsed.exports[1].span),
        "export const one"
    );
}

#[test]
fn parser_edge_cases_hashbang_without_a_newline_has_no_statement() {
    let (parsed, _) = parse("#!/usr/bin/env node import { foo } from './mod';");

    assert!(parsed.imports.is_empty());
    assert!(parsed.exports.is_empty());
}

#[test]
fn parser_edge_cases_hashbang_source_has_no_unscanned_statement() {
    let source = "#!/usr/bin/env node\nimport { foo } from './mod';\nexport * from './all';\n";
    let (parsed, _) = parse(source);

    assert!(!soll_parser::ts_parser::has_unscanned_module_statement(
        source, &parsed
    ));
}

// ── Unterminated strings ─────────────────────────────────────────────────────

#[test]
fn parser_edge_cases_unterminated_specifier_with_a_non_ascii_character_does_not_panic() {
    assert_eq!(
        import_specifiers("import x from 'é\nimport { b } from './b';\n"),
        ["é", "./b"]
    );
    assert_eq!(
        import_specifiers("import \"ü\nimport { b } from './b';\n"),
        ["ü", "./b"]
    );
    assert_eq!(
        export_sources("export * from 'é\nexport { b } from \"ü\nexport * as c from '日本"),
        ["é", "ü", "日本"]
    );
}

#[test]
fn parser_edge_cases_unterminated_ascii_specifier_keeps_its_last_character() {
    assert_eq!(
        import_specifiers("import x from './abc\nimport { b } from './b';\n"),
        ["./abc", "./b"]
    );
    assert_eq!(import_specifiers("import x from './abc"), ["./abc"]);
    assert_eq!(import_specifiers("import '"), [""]);
}

#[test]
fn parser_edge_cases_terminated_specifier_loses_both_quotes() {
    assert_eq!(
        import_specifiers("import x from 'é';\nimport \"./b\";\n"),
        ["é", "./b"]
    );
}

// ── Decorators ───────────────────────────────────────────────────────────────

#[test]
fn parser_edge_cases_decorator_export_class() {
    let source = "@decorator\nexport class Foo {}";
    let (parsed, interner) = parse(source);
    assert_eq!(parsed.exports.len(), 1);
    assert!(matches!(parsed.exports[0].kind, ExportKind::Named));
    assert_eq!(interner.resolve(parsed.exports[0].names[0].local.0), "Foo");
}

#[test]
fn parser_edge_cases_decorator_with_args_export_class() {
    let source = "@decorator(arg1, arg2)\nexport class Foo {}";
    let (parsed, interner) = parse(source);
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(interner.resolve(parsed.exports[0].names[0].local.0), "Foo");
}

#[test]
fn parser_edge_cases_decorator_chain_export() {
    let source = "@foo.bar.baz\nexport class Foo {}";
    let (parsed, interner) = parse(source);
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(interner.resolve(parsed.exports[0].names[0].local.0), "Foo");
}

#[test]
fn parser_edge_cases_decorator_export_default_class() {
    let source = "@decorator\nexport default class Foo {}";
    let (parsed, interner) = parse(source);
    assert_eq!(parsed.exports.len(), 1);
    assert!(matches!(parsed.exports[0].kind, ExportKind::Default));
    assert_eq!(interner.resolve(parsed.exports[0].names[0].local.0), "Foo");
}

#[test]
fn parser_edge_cases_stacked_decorators() {
    let source = "@dec1\n@dec2(args)\nexport class Foo {}";
    let (parsed, interner) = parse(source);
    assert_eq!(parsed.exports.len(), 1);
    assert_eq!(interner.resolve(parsed.exports[0].names[0].local.0), "Foo");
}

// ── Error recovery ───────────────────────────────────────────────────────────

#[test]
fn parser_edge_cases_empty_file() {
    let (parsed, _) = parse("");
    assert!(parsed.imports.is_empty());
    assert!(parsed.exports.is_empty());
}

#[test]
fn parser_edge_cases_garbage_only() {
    let (parsed, _) = parse("asdf 1234 @@@ +++");
    assert!(parsed.imports.is_empty());
    assert!(parsed.exports.is_empty());
}

#[test]
fn parser_edge_cases_malformed_import_recovers() {
    // Malformed import followed by valid import — recovery should pick up the second.
    let source = "import { from\nimport { foo } from './mod';";
    let (parsed, interner) = parse(source);
    // The second import should be parsed.
    assert!(
        parsed
            .imports
            .iter()
            .any(|i| i.specifier.resolve(&interner) == "./mod"),
        "expected import from './mod', got {:?}",
        parsed
            .imports
            .iter()
            .map(|i| i.specifier.resolve(&interner))
            .collect::<Vec<_>>()
    );
}

// ── Non-TS import specifiers ─────────────────────────────────────────────────

#[test]
fn parser_edge_cases_css_import() {
    let (parsed, interner) = parse("import './styles.css';");
    assert_eq!(parsed.imports.len(), 1);
    assert!(parsed.imports[0].is_side_effect);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "./styles.css"
    );
}

#[test]
fn parser_edge_cases_json_import() {
    let (parsed, interner) = parse("import data from './data.json';");
    assert_eq!(parsed.imports.len(), 1);
    assert_eq!(
        parsed.imports[0].specifier.resolve(&interner),
        "./data.json"
    );
}

#[test]
fn parser_edge_cases_svg_import() {
    let (parsed, interner) = parse("import './icon.svg';");
    assert_eq!(parsed.imports.len(), 1);
    assert!(parsed.imports[0].is_side_effect);
    assert_eq!(parsed.imports[0].specifier.resolve(&interner), "./icon.svg");
}
