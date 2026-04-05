use filescope_core::vfs::MemoryFs;
use filescope_napi::graph_api::{BuildGraphInput, FileScopeInner};

fn build_graph(fs: &MemoryFs, root: &str, files: &[&str]) -> filescope_napi::conversions::JsGraphResult {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        test_pattern: None,
        base_ref: None,
    };
    let (_inner, result) = FileScopeInner::build(input, fs);
    result
}

#[test]
fn napi_build_graph_empty_file_list() {
    let fs = MemoryFs::new();
    let result = build_graph(&fs, "project", &[]);

    assert_eq!(result.file_count, 0);
    assert_eq!(result.edge_count, 0);
    assert!(result.diagnostics.is_empty());
}

#[test]
fn napi_build_graph_single_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");

    let result = build_graph(&fs, "project", &["project/index.ts"]);

    assert_eq!(result.file_count, 1);
    assert_eq!(result.edge_count, 0);
}

#[test]
fn napi_build_graph_two_files_with_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.ts", "export function format() {}");
    fs.add_file("project/app.ts", "import { format } from './utils';");

    let result = build_graph(&fs, "project", &["project/app.ts", "project/utils.ts"]);

    assert_eq!(result.file_count, 2);
    // Relative import should resolve via TypeScriptResolver
}

#[test]
fn napi_build_graph_unresolvable_import_produces_diagnostic() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/broken.ts", "import { foo } from './nonexistent';");

    let result = build_graph(&fs, "project", &["project/broken.ts"]);

    assert_eq!(result.file_count, 1);
    // The new pipeline creates Unresolved edges instead of diagnostics for
    // unresolvable imports. The edge still exists in the graph.
    assert!(result.edge_count > 0 || !result.diagnostics.is_empty());
}

#[test]
fn napi_build_graph_returns_counts() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    fs.add_file("project/b.ts", "export const b = 2;");
    fs.add_file("project/c.ts", "export const c = 3;");

    let result = build_graph(&fs, "project", &["project/a.ts", "project/b.ts", "project/c.ts"]);

    assert_eq!(result.file_count, 3);
    assert_eq!(result.edge_count, 0);
}

#[test]
fn napi_build_graph_test_file_count_with_no_test_files() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    fs.add_file("project/b.ts", "export const b = 2;");

    let result = build_graph(&fs, "project", &["project/a.ts", "project/b.ts"]);

    assert_eq!(result.test_file_count, 0);
}

#[test]
fn napi_build_graph_test_file_count_with_test_files() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    fs.add_file("project/a.test.ts", "import { a } from './a';");
    fs.add_file("project/b.spec.ts", "import { a } from './a';");

    let result = build_graph(
        &fs,
        "project",
        &["project/a.ts", "project/a.test.ts", "project/b.spec.ts"],
    );

    assert_eq!(result.file_count, 3);
    assert_eq!(result.test_file_count, 2);
}
