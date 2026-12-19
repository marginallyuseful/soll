use soll_core::{DiagnosticBag, FileId, Interner};
use soll_parser::ts_parser::parse_typescript;

fn import_specifiers(source: &str, is_tsx: bool) -> Vec<String> {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("test.ts"));
    let parsed = parse_typescript(
        source,
        file_id,
        is_tsx,
        false,
        &mut interner,
        &mut diagnostics,
    );
    parsed
        .imports
        .iter()
        .map(|import| import.specifier.resolve(&interner).to_string())
        .collect()
}

fn assert_later_import_is_kept(statement: &str) {
    let source = format!("import {{ a }} from './a';\n{statement}\nimport {{ b }} from './b';\n");
    assert_eq!(
        import_specifiers(&source, false),
        ["./a", "./b"],
        "imports around: {statement}"
    );
}

#[test]
fn regex_literal_with_a_quote_class_keeps_the_later_import() {
    assert_later_import_is_kept(r#"const re = /["'`]/;"#);
}

#[test]
fn regex_literal_with_a_backtick_keeps_the_later_import() {
    assert_later_import_is_kept("const re = /`/g;");
}

#[test]
fn regex_literal_with_a_double_quote_in_a_call_keeps_the_later_import() {
    assert_later_import_is_kept(r#"function strip(s: string) { return s.replace(/"/g, ''); }"#);
}

#[test]
fn regex_literal_with_a_single_quote_in_an_array_keeps_the_later_import() {
    assert_later_import_is_kept("const list = [/'/, 1];");
}

#[test]
fn regex_literal_with_a_backtick_in_a_template_expression_keeps_the_later_import() {
    assert_later_import_is_kept(r#"const text = `${"a".replace(/`/g, "")}`;"#);
}

#[test]
fn regex_literal_after_a_keyword_keeps_the_later_import() {
    assert_later_import_is_kept("function f(s: string) { return /'/.test(s); }");
    assert_later_import_is_kept("const kind = typeof /`/;");
}

#[test]
fn regex_literal_after_an_arrow_or_an_operator_keeps_the_later_import() {
    assert_later_import_is_kept("const f = (s: string) => /\"/.test(s);");
    assert_later_import_is_kept("const ok = a && /`/.test(a) || !/'/.test(a);");
    assert_later_import_is_kept("const re = cond ? /'/ : /\"/;");
}

#[test]
fn regex_literal_with_braces_keeps_the_later_import() {
    assert_later_import_is_kept("const re = /a{2,}[{]\\//;");
    assert_later_import_is_kept("function f() { return /}/; }");
}

#[test]
fn regex_literal_division_is_not_a_regex() {
    assert_later_import_is_kept("const half = total / 2; const s = 'it'; const q = a / b / c;");
    assert_later_import_is_kept("const r = (a + b) / 2 + list[0] / 3; const s = \"x\";");
    assert_later_import_is_kept("function f() { const x = w / 2; const y = `${h / 2}`; }");
}

#[test]
fn regex_literal_jsx_closing_tags_are_not_regex_literals() {
    let source = "import { a } from './a';\n\
                  export const View = () => (\n\
                  \x20 <div className=\"x\">\n\
                  \x20   <span>{label}</span> / <b>it's</b>\n\
                  \x20   <br />\n\
                  \x20 </div>\n\
                  );\n\
                  import { b } from './b';\n";
    assert_eq!(import_specifiers(source, true), ["./a", "./b"]);
}

#[test]
fn regex_literal_string_does_not_run_past_its_line() {
    let source = "import { a } from './a';\n\
                  const view = <p>don't</p>;\n\
                  import { b } from './b';\n";
    assert_eq!(import_specifiers(source, true), ["./a", "./b"]);
}

#[test]
fn regex_literal_comments_and_strings_with_slashes_keep_the_later_import() {
    assert_later_import_is_kept("const url = 'http://example.invalid/a'; // it's a note");
    assert_later_import_is_kept("const x = 1; /* don't */ const y = a /* \" */ / 2;");
}

#[test]
fn regex_literal_after_a_line_comment_keeps_the_later_import() {
    assert_later_import_is_kept("const list = [\n  // matches quotes\n  /['\"`]/,\n];");
    assert_later_import_is_kept("const re = // it's here\n  /`/;");
}

#[test]
fn regex_literal_after_a_block_comment_keeps_the_later_import() {
    assert_later_import_is_kept("const list = [/* quotes */ /`/, 1];");
}

#[test]
fn regex_literal_division_after_a_line_with_a_url_string_is_not_a_regex() {
    assert_later_import_is_kept("const rate = total\n  / 2; const s = 'a/b';");
}

#[test]
fn regex_literal_division_after_a_non_null_assertion_is_not_a_regex() {
    assert_later_import_is_kept(
        "function half(a?: number) { return a! / 2; } const g = (c: number) => c / 2;",
    );
    assert_later_import_is_kept("const r = { x: list[0]! / 2 }; const s = 1 / 2;");
    assert_later_import_is_kept("const r = { x: load()! / 2 }; const s = 1 / 2;");
}

#[test]
fn regex_literal_negation_after_a_keyword_or_an_operator_is_still_a_regex() {
    assert_later_import_is_kept("function f(s: string) { return!/'/.test(s); }");
    assert_later_import_is_kept("const ok = (s: string) => !/`/.test(s);");
    assert_later_import_is_kept("const ok = a !== /'/.source;");
}

#[test]
fn regex_literal_tsx_division_after_a_non_null_assertion_keeps_the_later_statements() {
    let source = "import { a } from './a';\n\
                  export const Row = () => <td>{count! / total}</td>;\n\
                  export const later = 1;\n\
                  import { b } from './b';\n";
    assert_eq!(import_specifiers(source, true), ["./a", "./b"]);
    assert_eq!(export_names(source, true), ["Row", "later"]);
}

#[test]
fn regex_literal_division_after_an_identifier_named_of_is_not_a_regex() {
    assert_later_import_is_kept(
        "const of = 4; function f() { return { half: of / 2 }; } const s = 1 / 2;",
    );
    assert_later_import_is_kept("function f(of: number) { return of / 2; } const s = 1 / 2;");
}

#[test]
fn regex_literal_after_the_of_keyword_of_a_loop_keeps_the_later_import() {
    assert_later_import_is_kept("for (const part of /'/[Symbol.split]('a')) { use(part); }");
    assert_later_import_is_kept("for (const [part] of /`/[Symbol.matchAll]('a')) { use(part); }");
}

fn export_names(source: &str, is_tsx: bool) -> Vec<String> {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("test.ts"));
    let parsed = parse_typescript(
        source,
        file_id,
        is_tsx,
        false,
        &mut interner,
        &mut diagnostics,
    );
    parsed
        .exports
        .iter()
        .flat_map(|export| export.names.iter())
        .map(|name| interner.resolve(name.exported.0).to_string())
        .collect()
}

fn unscanned(source: &str) -> bool {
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
    soll_parser::ts_parser::has_unscanned_module_statement(source, &parsed)
}

#[test]
fn regex_literal_scan_check_finds_no_statement_in_plain_sources() {
    assert!(!unscanned(
        "#!/usr/bin/env node\nimport { a } from './a';\n  import b from './b';\nexport * from './c';\n\
         export { d } from './d';\nexport type { E } from './e';\nimport './f';\n\
         const lazy = import('./g');\nconst important = import.meta.url;\nexport const h = 1;\n"
    ));
}

#[test]
fn regex_literal_scan_check_does_not_count_an_import_equals_declaration() {
    assert!(!unscanned(
        "import fs = require('fs');\nimport { a } from './a';\nimport $ = require('./jquery');\n"
    ));
}

#[test]
fn regex_literal_scan_check_finds_an_import_the_scanner_did_not_read() {
    assert!(unscanned(
        "import { a } from './a';\nif (a) /`/.test(a);\nimport { b } from './b';\n"
    ));
    assert!(unscanned(
        "import { a } from './a';\nif (a) /`/.test(a);\nexport * from './b';\n"
    ));
    assert!(unscanned(
        "export const sample = `\nimport { ghost } from './ghost';\n`;\n"
    ));
}
