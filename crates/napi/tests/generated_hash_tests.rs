use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

/// Helper: build a SollInner with source files.
fn build_with_files(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _) = SollInner::build(input, fs).expect("the graph builds");
    inner
}

#[test]
fn compute_hash_returns_16_char_hex() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/index.ts", "export const x = 1;");
    fs.add_file("project/dist/index.js", "const x = 1;");

    let inner = build_with_files(
        &fs,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );
    let hash = inner.compute_generated_hash("dist/index.js", &["src/index.ts".to_string()]);

    assert!(hash.is_some());
    let h = hash.unwrap();
    assert_eq!(h.len(), 16);
    assert!(h.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn compute_hash_is_deterministic() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/index.ts", "export const x = 1;");
    fs.add_file("project/dist/index.js", "const x = 1;");

    let inner = build_with_files(
        &fs,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );
    let h1 = inner
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();
    let h2 = inner
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();

    assert_eq!(h1, h2);
}

#[test]
fn compute_hash_changes_when_source_content_differs() {
    let mut fs1 = MemoryFs::new();
    fs1.add_file("project/src/index.ts", "export const x = 1;");
    fs1.add_file("project/dist/index.js", "const x = 1;");

    let mut fs2 = MemoryFs::new();
    fs2.add_file("project/src/index.ts", "export const x = 2;");
    fs2.add_file("project/dist/index.js", "const x = 2;");

    let inner1 = build_with_files(
        &fs1,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );
    let inner2 = build_with_files(
        &fs2,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );

    let h1 = inner1
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();
    let h2 = inner2
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();

    assert_ne!(h1, h2);
}

#[test]
fn compute_hash_returns_none_for_unknown_dist() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/index.ts", "export const x = 1;");

    let inner = build_with_files(&fs, "project", &["project/src/index.ts"]);
    let hash = inner.compute_generated_hash("nonexistent.js", &["src/index.ts".to_string()]);

    assert!(hash.is_none());
}

#[test]
fn compute_hash_includes_transitive_deps() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/utils.ts", "export function fmt() {}");
    fs.add_file(
        "project/src/index.ts",
        "import { fmt } from './utils';\nexport const x = fmt();",
    );
    fs.add_file("project/dist/index.js", "const x = 1;");

    let inner = build_with_files(
        &fs,
        "project",
        &[
            "project/src/utils.ts",
            "project/src/index.ts",
            "project/dist/index.js",
        ],
    );

    // Hash with transitive dep should differ from hash without it
    let hash_with_dep = inner
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();

    // Build a version without the transitive dep
    let mut fs_no_dep = MemoryFs::new();
    fs_no_dep.add_file("project/src/index.ts", "export const x = 1;");
    fs_no_dep.add_file("project/dist/index.js", "const x = 1;");
    let inner_no_dep = build_with_files(
        &fs_no_dep,
        "project",
        &["project/src/index.ts", "project/dist/index.js"],
    );
    let hash_without_dep = inner_no_dep
        .compute_generated_hash("dist/index.js", &["src/index.ts".to_string()])
        .unwrap();

    assert_ne!(hash_with_dep, hash_without_dep);
}
