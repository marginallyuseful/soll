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
