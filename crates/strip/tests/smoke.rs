//! Smoke test — verifies the crate compiles and the public placeholder
//! function is reachable.

#[test]
fn parses_valid_typescript() {
    let tree = soll_strip::parse::parse(b"const x = 1;\n", soll_strip::Language::Typescript)
        .expect("valid TS must parse");
    assert!(!tree.root_node().has_error());
}

#[test]
fn parses_valid_tsx() {
    let tree = soll_strip::parse::parse(b"const x = <div />;\n", soll_strip::Language::Tsx)
        .expect("valid TSX must parse");
    assert!(!tree.root_node().has_error());
}

#[test]
fn rejects_invalid_typescript() {
    let result = soll_strip::parse::parse(b"const = ;\n", soll_strip::Language::Typescript);
    assert!(matches!(
        result,
        Err(soll_strip::StripError::ParseFailed { .. })
    ));
}

#[test]
fn crate_compiles_and_strip_is_callable() {
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    // Identical inputs must produce a zero-essential-byte output that equals before.
    let before = b"const x = 1;\n";
    let after = b"const x = 1;\n";
    let result =
        soll_strip::strip(before, after, &opts).expect("strip must succeed on identical inputs");
    assert_eq!(result.bytes, before);
    assert_eq!(result.essential_byte_count, 0);
    assert_eq!(result.total_byte_count, before.len() as u64);
}
