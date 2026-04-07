//! WATCH-011: Rebuild correctness integration tests.
//!
//! Verifies that rebuild() produces a graph equivalent to a fresh FileScope build.
//! Each test: build → mutate → rebuild → fresh build on same state → compare.

use filescope_core::vfs::MemoryFs;
use filescope_napi::graph_api::{BuildGraphInput, FileScopeInner};

fn build_fresh(
    fs: &MemoryFs,
    root: &str,
    files: &[&str],
) -> (FileScopeInner, filescope_napi::conversions::JsGraphResult) {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    FileScopeInner::build(input, fs)
}

fn sorted_files(scope: &FileScopeInner) -> Vec<String> {
    let mut files = scope.get_files();
    files.sort();
    files
}

#[test]
fn rebuild_correctness_no_changes_matches_fresh() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import { helper } from './helper';");
    fs.add_file("project/helper.ts", "export function helper() {}");
    fs.add_file("project/utils.ts", "export const VERSION = '1.0';");

    let files = &["project/index.ts", "project/helper.ts", "project/utils.ts"];

    let (mut scope, _) = build_fresh(&fs, "project", files);
    let _rebuilt = scope.rebuild(vec![], &fs);

    let (fresh_scope, fresh_result) = build_fresh(&fs, "project", files);

    let rebuilt_result = scope.get_graph_result();
    assert_eq!(rebuilt_result.file_count, fresh_result.file_count);
    assert_eq!(rebuilt_result.edge_count, fresh_result.edge_count);
    assert_eq!(sorted_files(&scope), sorted_files(&fresh_scope));
}

#[test]
fn rebuild_correctness_after_modification_matches_fresh() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    fs.add_file("project/utils.ts", "export function foo() {}");

    let files = &["project/index.ts", "project/utils.ts"];
    let (mut scope, _) = build_fresh(&fs, "project", files);

    // Modify index.ts to add an import
    fs.add_file(
        "project/index.ts",
        "import { foo } from './utils';\nexport const x = foo();",
    );

    let _rebuilt = scope.rebuild(vec!["project/index.ts".into()], &fs);

    // Build fresh on the same modified state
    let (_fresh_scope, fresh_result) = build_fresh(&fs, "project", files);

    let rebuilt_result = scope.get_graph_result();
    assert_eq!(rebuilt_result.file_count, fresh_result.file_count);
    assert_eq!(rebuilt_result.edge_count, fresh_result.edge_count);
}

#[test]
fn rebuild_correctness_after_addition_matches_fresh() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");

    let (mut scope, _) = build_fresh(&fs, "project", &["project/index.ts"]);

    // Add a new file that imports index
    fs.add_file("project/consumer.ts", "import { x } from './index';");

    let _rebuilt = scope.rebuild(vec!["project/consumer.ts".into()], &fs);

    // Fresh build includes both files
    let all_files = &["project/index.ts", "project/consumer.ts"];
    let (fresh_scope, fresh_result) = build_fresh(&fs, "project", all_files);

    let rebuilt_result = scope.get_graph_result();
    assert_eq!(rebuilt_result.file_count, fresh_result.file_count);
    assert_eq!(rebuilt_result.edge_count, fresh_result.edge_count);
    assert_eq!(sorted_files(&scope), sorted_files(&fresh_scope));
}

#[test]
fn rebuild_correctness_after_deletion_matches_fresh() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import { foo } from './utils';");
    fs.add_file("project/utils.ts", "export function foo() {}");
    fs.add_file("project/extra.ts", "export const y = 2;");

    let files = &["project/index.ts", "project/utils.ts", "project/extra.ts"];
    let (mut scope, _) = build_fresh(&fs, "project", files);

    // Delete extra.ts
    fs.remove_file("project/extra.ts");

    let _rebuilt = scope.rebuild(vec!["project/extra.ts".into()], &fs);

    // Fresh build with remaining files
    let remaining = &["project/index.ts", "project/utils.ts"];
    let (fresh_scope, fresh_result) = build_fresh(&fs, "project", remaining);

    let rebuilt_result = scope.get_graph_result();
    assert_eq!(rebuilt_result.file_count, fresh_result.file_count);
    assert_eq!(rebuilt_result.edge_count, fresh_result.edge_count);
    assert_eq!(sorted_files(&scope), sorted_files(&fresh_scope));
}
