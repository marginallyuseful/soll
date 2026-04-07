//! Tests for NAPI FileScope rebuild functionality.
//!
//! WATCH-005: napi_cache tests verify FlatFileCache wiring in constructor.
//! WATCH-006: rebuild tests verify the rebuild() method on FileScopeInner.

use filescope_core::vfs::MemoryFs;
use filescope_napi::graph_api::{BuildGraphInput, FileScopeInner};

fn build_scope(fs: &MemoryFs, root: &str, files: &[&str]) -> FileScopeInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _result) = FileScopeInner::build(input, fs);
    inner
}

// --- WATCH-005: Cache wiring tests ---

#[test]
fn napi_cache_file_set_is_populated() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    fs.add_file("project/utils.ts", "export function foo() {}");

    let scope = build_scope(&fs, "project", &["project/index.ts", "project/utils.ts"]);

    // file_set should contain root-relative paths for all files
    let files = scope.get_files();
    assert_eq!(files.len(), 2);
}

#[test]
fn napi_cache_extension_index_is_populated() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    fs.add_file("project/utils.ts", "import { x } from './index';");

    let scope = build_scope(&fs, "project", &["project/index.ts", "project/utils.ts"]);

    // Extension index enables O(1) resolution — import resolves correctly
    let result = scope.get_graph_result();
    assert!(
        result.edge_count > 0,
        "extension index should enable import resolution"
    );
}

// --- WATCH-006: Rebuild tests ---

#[test]
fn rebuild_no_changes_produces_equivalent_graph() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    fs.add_file("project/utils.ts", "import { x } from './index';");

    let mut scope = build_scope(&fs, "project", &["project/index.ts", "project/utils.ts"]);

    let original = scope.get_graph_result();
    let original_files = original.file_count;
    let original_edges = original.edge_count;

    // Rebuild with no changed files
    let rebuilt = scope.rebuild(vec![], &fs);

    assert_eq!(rebuilt.file_count, original_files);
    assert_eq!(rebuilt.edge_count, original_edges);
}

#[test]
fn rebuild_after_file_modification_updates_graph() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    fs.add_file("project/utils.ts", "export function foo() {}");
    // No import edge initially
    let mut scope = build_scope(&fs, "project", &["project/index.ts", "project/utils.ts"]);

    let original = scope.get_graph_result();
    assert_eq!(original.edge_count, 0, "no imports initially");

    // Modify index.ts to import from utils
    fs.add_file(
        "project/index.ts",
        "import { foo } from './utils';\nexport const x = foo();",
    );

    let rebuilt = scope.rebuild(vec!["project/index.ts".into()], &fs);

    assert_eq!(rebuilt.file_count, 2);
    assert!(
        rebuilt.edge_count > 0,
        "rebuild should pick up new import edge"
    );
}

#[test]
fn rebuild_after_file_addition_includes_new_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");

    let mut scope = build_scope(&fs, "project", &["project/index.ts"]);
    assert_eq!(scope.get_graph_result().file_count, 1);

    // Add a new file
    fs.add_file("project/utils.ts", "import { x } from './index';");

    let rebuilt = scope.rebuild(vec!["project/utils.ts".into()], &fs);

    assert_eq!(rebuilt.file_count, 2, "new file should be in graph");
}

#[test]
fn rebuild_after_file_deletion_removes_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    fs.add_file("project/utils.ts", "import { x } from './index';");

    let mut scope = build_scope(&fs, "project", &["project/index.ts", "project/utils.ts"]);
    assert_eq!(scope.get_graph_result().file_count, 2);

    // Remove utils.ts
    fs.remove_file("project/utils.ts");

    let rebuilt = scope.rebuild(vec!["project/utils.ts".into()], &fs);

    assert_eq!(
        rebuilt.file_count, 1,
        "deleted file should be removed from graph"
    );
}

#[test]
fn rebuild_reuses_cache_for_unchanged_files() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    fs.add_file("project/b.ts", "export const b = 2;");
    fs.add_file(
        "project/c.ts",
        "import { a } from './a';\nimport { b } from './b';",
    );

    let mut scope = build_scope(
        &fs,
        "project",
        &["project/a.ts", "project/b.ts", "project/c.ts"],
    );

    // Modify only a.ts — b.ts and c.ts should come from cache
    fs.add_file("project/a.ts", "export const a = 42;");

    let rebuilt = scope.rebuild(vec!["project/a.ts".into()], &fs);

    // Graph should still be valid
    assert_eq!(rebuilt.file_count, 3);
}
