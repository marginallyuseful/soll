use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};
use std::fs;
use std::path::Path;

/// Helper: build a SollInner rooted at a temp directory.
fn build_with_root(root: &Path) -> SollInner {
    let fs = MemoryFs::new();
    let input = BuildGraphInput {
        root: root.to_string_lossy().to_string(),
        files: vec![],
        base_ref: None,
        config: None,
    };
    let (inner, _) = SollInner::build(input, &fs).expect("the graph builds");
    inner
}

#[test]
fn get_generated_header_parses_complete_header() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist").join("index.js");
    fs::create_dir_all(dist.parent().unwrap()).unwrap();
    fs::write(
        &dist,
        "// @soll-generated\n// @soll-source src/index.ts\n// @soll-hash a1b2c3d4e5f6a7b8\n// @end-soll-generated\nconst x = 1;",
    )
    .unwrap();

    let inner = build_with_root(dir.path());
    let header = inner.get_generated_header("dist/index.js");

    assert!(header.is_some());
    let h = header.unwrap();
    assert_eq!(h.sources, vec!["src/index.ts"]);
    assert_eq!(h.hash.as_deref(), Some("a1b2c3d4e5f6a7b8"));
}

#[test]
fn get_generated_header_returns_none_for_no_header() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist").join("index.js");
    fs::create_dir_all(dist.parent().unwrap()).unwrap();
    fs::write(&dist, "const x = 1;\n").unwrap();

    let inner = build_with_root(dir.path());
    let header = inner.get_generated_header("dist/index.js");

    assert!(header.is_none());
}

#[test]
fn get_generated_header_returns_none_for_missing_file() {
    let dir = tempfile::tempdir().unwrap();
    let inner = build_with_root(dir.path());
    let header = inner.get_generated_header("nonexistent/index.js");

    assert!(header.is_none());
}

#[test]
fn get_generated_header_returns_none_for_unknown_extension() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist").join("output.xyz");
    fs::create_dir_all(dist.parent().unwrap()).unwrap();
    fs::write(
        &dist,
        "// @soll-generated\n// @soll-source src/a.ts\n// @soll-hash abcd\n// @end-soll-generated\n",
    )
    .unwrap();

    let inner = build_with_root(dir.path());
    let header = inner.get_generated_header("dist/output.xyz");

    assert!(header.is_none());
}

#[test]
fn get_generated_header_extracts_multiple_sources() {
    let dir = tempfile::tempdir().unwrap();
    let dist = dir.path().join("dist").join("bundle.js");
    fs::create_dir_all(dist.parent().unwrap()).unwrap();
    fs::write(
        &dist,
        "// @soll-generated\n// @soll-source src/a.ts\n// @soll-source src/b.ts\n// @soll-hash 1234567890abcdef\n// @end-soll-generated\n",
    )
    .unwrap();

    let inner = build_with_root(dir.path());
    let h = inner.get_generated_header("dist/bundle.js").unwrap();
    assert_eq!(h.sources, vec!["src/a.ts", "src/b.ts"]);
}
