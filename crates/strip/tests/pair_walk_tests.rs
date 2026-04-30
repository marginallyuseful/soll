//! Tests for the pair-walk alignment between two parsed trees.

use soll_strip::pair_walk::{pair_walk, PairWalkOutput};
use soll_strip::parse::parse;
use soll_strip::Language;

fn align(before: &[u8], after: &[u8], strip_comments: bool) -> PairWalkOutput {
    let bt = parse(before, Language::Typescript).expect("before parse");
    let at = parse(after, Language::Typescript).expect("after parse");
    pair_walk(&bt, before, &at, after, strip_comments)
}

#[test]
fn identical_sources_have_no_essential_ranges() {
    let out = align(b"const x = 1;\n", b"const x = 1;\n", false);
    assert!(out.essential_ranges.is_empty());
}

#[test]
fn quote_only_change_has_no_essential_ranges() {
    let out = align(b"const x = 'hi';\n", b"const x = \"hi\";\n", false);
    assert!(out.essential_ranges.is_empty());
}

#[test]
fn identifier_rename_creates_essential_range() {
    let out = align(b"const foo = 1;\n", b"const bar = 1;\n", false);
    assert_eq!(out.essential_ranges.len(), 1);
    let (start, end) = out.essential_ranges[0];
    assert_eq!(&b"const bar = 1;\n"[start..end], b"bar");
}

#[test]
fn literal_value_change_creates_essential_range() {
    let out = align(b"const x = 1;\n", b"const x = 2;\n", false);
    assert_eq!(out.essential_ranges.len(), 1);
    let (start, end) = out.essential_ranges[0];
    assert_eq!(&b"const x = 2;\n"[start..end], b"2");
}

#[test]
fn inserted_statement_creates_essential_range_for_only_inserted_line() {
    let out = align(
        b"const a = 1;\nconst c = 3;\n",
        b"const a = 1;\nconst b = 2;\nconst c = 3;\n",
        false,
    );
    // Exactly one essential range covering "const b = 2;" (plus optional trailing newline)
    assert_eq!(out.essential_ranges.len(), 1);
    let (start, end) = out.essential_ranges[0];
    let span = &b"const a = 1;\nconst b = 2;\nconst c = 3;\n"[start..end];
    assert!(span.starts_with(b"const b = 2"), "span was {:?}", span);
}
