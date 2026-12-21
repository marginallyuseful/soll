use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

/// Helper: build a minimal SollInner with no files.
fn build_empty() -> SollInner {
    let fs = MemoryFs::new();
    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec![],
        base_ref: None,
        config: None,
    };
    let (inner, _) = SollInner::build(input, &fs).expect("the graph builds");
    inner
}

#[test]
fn stamp_content_prepends_header_to_clean_js() {
    let inner = build_empty();
    let content = "const x = 1;\n";
    let result = inner
        .stamp_generated_content(content, &["src/index.ts"], "a1b2c3d4e5f6a7b8", "js")
        .unwrap();

    assert!(result.starts_with("// @soll-generated\n"));
    assert!(result.contains("// @soll-source src/index.ts\n"));
    assert!(result.contains("// @soll-hash a1b2c3d4e5f6a7b8\n"));
    assert!(result.contains("// @end-soll-generated\n"));
    assert!(result.ends_with("const x = 1;\n"));
}

#[test]
fn stamp_content_replaces_existing_header() {
    let inner = build_empty();
    let content =
        "// @soll-generated\n// @soll-source old.ts\n// @soll-hash 0000000000000000\n// @end-soll-generated\nconst x = 1;";
    let result = inner
        .stamp_generated_content(content, &["new.ts"], "aaaaaaaaaaaaaaaa", "js")
        .unwrap();

    assert!(result.contains("// @soll-source new.ts\n"));
    assert!(result.contains("// @soll-hash aaaaaaaaaaaaaaaa\n"));
    assert!(!result.contains("old.ts"));
    assert!(result.ends_with("const x = 1;"));
}

#[test]
fn stamp_content_sorts_sources() {
    let inner = build_empty();
    let content = "const x = 1;\n";
    let result = inner
        .stamp_generated_content(content, &["z.ts", "a.ts"], "0000000000000000", "js")
        .unwrap();

    let a_pos = result.find("@soll-source a.ts").unwrap();
    let z_pos = result.find("@soll-source z.ts").unwrap();
    assert!(a_pos < z_pos);
}

#[test]
fn stamp_content_rejects_unknown_extension() {
    let inner = build_empty();
    let result = inner.stamp_generated_content("content", &["src.ts"], "hash", "xyz");
    assert!(result.is_err());
}

#[test]
fn stamp_content_works_with_python_syntax() {
    let inner = build_empty();
    let content = "x = 1\n";
    let result = inner
        .stamp_generated_content(content, &["main.py"], "a1b2c3d4e5f6a7b8", "py")
        .unwrap();

    assert!(result.starts_with("# @soll-generated\n"));
    assert!(result.contains("# @soll-hash a1b2c3d4e5f6a7b8\n"));
}
