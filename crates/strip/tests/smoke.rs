//! Smoke tests — verifies the crate compiles and the public API is correct.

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

#[test]
fn formatter_only_change_returns_before_bytes() {
    let before = b"const x = 'foo';\n";
    let after = b"const x = \"foo\";\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let out = soll_strip::strip(before, after, &opts).expect("strip");
    assert_eq!(out.bytes, before);
    assert_eq!(out.essential_byte_count, 0);
}

#[test]
fn essential_change_emits_after_bytes_in_changed_region() {
    let before = b"const x = 1;\n";
    let after = b"const x = 2;\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let out = soll_strip::strip(before, after, &opts).expect("strip");
    assert_eq!(out.bytes, after);
    assert!(out.essential_byte_count > 0);
}

#[test]
fn mixed_change_preserves_before_style_around_essential_edit() {
    // Before uses single quotes everywhere. After uses double quotes (formatter
    // change) AND renames `foo` to `bar`. Output must keep single quotes but
    // reflect the rename.
    let before = b"const foo = 'hi';\nconst other = 'there';\n";
    let after = b"const bar = \"hi\";\nconst other = \"there\";\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let out = soll_strip::strip(before, after, &opts).expect("strip");
    assert!(
        std::str::from_utf8(&out.bytes).unwrap().contains("'hi'"),
        "output must keep single quotes"
    );
    assert!(
        std::str::from_utf8(&out.bytes).unwrap().contains("'there'"),
        "output must keep single quotes for unchanged region"
    );
    assert!(
        std::str::from_utf8(&out.bytes).unwrap().contains("bar"),
        "output must reflect identifier rename"
    );
    assert!(
        !std::str::from_utf8(&out.bytes).unwrap().contains("foo"),
        "output must drop the renamed identifier"
    );
}

#[test]
fn rejects_non_utf8_input() {
    let before: &[u8] = &[0xff, 0xfe, 0xfd];
    let after: &[u8] = b"const x = 1;\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let err = soll_strip::strip(before, after, &opts).unwrap_err();
    assert!(matches!(
        err,
        soll_strip::StripError::InvalidEncoding { .. }
    ));
}

#[test]
fn empty_before_emits_after_verbatim() {
    let after = b"const x = 1;\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let out = soll_strip::strip(b"", after, &opts).expect("strip");
    assert_eq!(out.bytes, after);
    assert_eq!(out.essential_byte_count, after.len() as u64);
    assert_eq!(out.total_byte_count, after.len() as u64);
}
