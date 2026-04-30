//! Tests for the canonical-view projection.

use soll_strip::canonical::{canonicalize, CanonicalKind};
use soll_strip::parse::parse;
use soll_strip::Language;

fn kinds(source: &[u8]) -> Vec<CanonicalKind> {
    let tree = parse(source, Language::Typescript).expect("parse");
    canonicalize(&tree, source, false)
        .tokens
        .into_iter()
        .map(|t| t.kind)
        .collect()
}

#[test]
fn whitespace_only_change_yields_identical_kinds() {
    let a = kinds(b"const x = 1;\n");
    let b = kinds(b"const  x   =\n  1 ;\n");
    assert_eq!(a, b);
}

#[test]
fn blank_lines_are_stripped() {
    let a = kinds(b"const x = 1;\nconst y = 2;\n");
    let b = kinds(b"const x = 1;\n\n\nconst y = 2;\n");
    assert_eq!(a, b);
}

#[test]
fn bom_does_not_affect_canonical_stream() {
    let a = kinds(b"const x = 1;\n");
    let b = kinds("\u{feff}const x = 1;\n".as_bytes());
    assert_eq!(a, b);
}

#[test]
fn quote_style_is_normalized() {
    let single = kinds(b"const x = 'foo';\n");
    let double = kinds(b"const x = \"foo\";\n");
    let backtick = kinds(b"const x = `foo`;\n");
    assert_eq!(single, double);
    assert_eq!(single, backtick);
}

#[test]
fn trailing_commas_are_dropped() {
    let with = kinds(b"const x = [1, 2, 3,];\n");
    let without = kinds(b"const x = [1, 2, 3];\n");
    assert_eq!(with, without);
}

#[test]
fn trailing_commas_in_object_are_dropped() {
    let with = kinds(b"const x = { a: 1, b: 2, };\n");
    let without = kinds(b"const x = { a: 1, b: 2 };\n");
    assert_eq!(with, without);
}

#[test]
fn trailing_commas_in_params_are_dropped() {
    let with = kinds(b"function f(a, b,) {}\n");
    let without = kinds(b"function f(a, b) {}\n");
    assert_eq!(with, without);
}

#[test]
fn arrow_fn_single_param_parens_are_equivalent() {
    let with = kinds(b"const f = (x) => x;\n");
    let without = kinds(b"const f = x => x;\n");
    assert_eq!(with, without);
}

#[test]
fn redundant_grouping_parens_are_dropped() {
    let with = kinds(b"const x = ((1 + 2));\n");
    let without = kinds(b"const x = (1 + 2);\n");
    assert_eq!(with, without);
}

#[test]
fn trailing_semicolons_are_dropped() {
    let with = kinds(b"const x = 1;\nconst y = 2;\n");
    let without = kinds(b"const x = 1\nconst y = 2\n");
    assert_eq!(with, without);
}

#[test]
fn line_wrap_only_difference_is_equivalent() {
    let one_line = kinds(b"call(a, b, c);\n");
    let multi = kinds(b"call(\n  a,\n  b,\n  c,\n);\n");
    assert_eq!(one_line, multi);
}

fn kinds_with(source: &[u8], strip_comments: bool) -> Vec<CanonicalKind> {
    let tree = parse(source, Language::Typescript).expect("parse");
    canonicalize(&tree, source, strip_comments)
        .tokens
        .into_iter()
        .map(|t| t.kind)
        .collect()
}

#[test]
fn comments_are_preserved_when_flag_is_off() {
    let with_comment = kinds_with(b"// hello\nconst x = 1;\n", false);
    let without = kinds_with(b"const x = 1;\n", false);
    assert_ne!(with_comment, without);
}

#[test]
fn comments_are_dropped_when_flag_is_on() {
    let with_comment = kinds_with(b"// hello\nconst x = 1;\n", true);
    let without = kinds_with(b"const x = 1;\n", true);
    assert_eq!(with_comment, without);
}

#[test]
fn block_comments_are_dropped_when_flag_is_on() {
    let with = kinds_with(b"/* hi */\nconst x = 1;\n", true);
    let without = kinds_with(b"const x = 1;\n", true);
    assert_eq!(with, without);
}
