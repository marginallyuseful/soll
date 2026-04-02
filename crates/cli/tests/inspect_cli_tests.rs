//! Integration tests for the `filescope inspect` sub-command logic.
//!
//! Tests operate directly on the library API (`inspect_file`) with in-memory
//! filesystems so they run without the real filesystem and produce
//! deterministic results.

use std::path::{Path, PathBuf};

use filescope_cli::inspect::inspect_file;
use filescope_core::{MemoryFs, WorkspaceTopology};
use filescope_graph::facts_pipeline::FactsPipelineBuilder;

// ── helpers ──────────────────────────────────────────────────────────────────

/// Build a graph with the given MemoryFs fixtures rooted at `/p`.
fn build(fs: &MemoryFs, files: &[&str]) -> filescope_graph::facts_pipeline::GraphBuildResult {
    let paths: Vec<PathBuf> = files.iter().map(|s| PathBuf::from(s)).collect();
    let topology = WorkspaceTopology::empty();
    FactsPipelineBuilder::new().build(&paths, Path::new("/p"), &topology, fs)
}

// ── inspect_cli tests ────────────────────────────────────────────────────────

#[test]
fn inspect_cli_unknown_file_returns_file_not_found_error() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);

    let (data, errors) = inspect_file("src/missing.ts", Path::new("/p"), &result);
    assert!(data.is_none(), "must have no data for unknown file");
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "FILE_NOT_FOUND");
}

#[test]
fn inspect_cli_known_file_returns_ok_with_data() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);

    let (data, errors) = inspect_file("src/a.ts", Path::new("/p"), &result);
    assert!(errors.is_empty(), "must have no errors for known file");
    let data = data.expect("data must be present");
    assert_eq!(data.path, "src/a.ts");
}

#[test]
fn inspect_cli_forward_edges_list_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let (data, errors) = inspect_file("src/b.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    assert_eq!(data.path, "src/b.ts");
    assert!(
        !data.imports.is_empty(),
        "b.ts must have at least one forward edge"
    );
    let import_paths: Vec<&str> = data.imports.iter().map(|e| e.path.as_str()).collect();
    assert!(
        import_paths.contains(&"src/a.ts"),
        "imports must contain src/a.ts, got: {import_paths:?}"
    );
}

#[test]
fn inspect_cli_reverse_edges_list_imported_by() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let (data, errors) = inspect_file("src/a.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    assert_eq!(data.path, "src/a.ts");
    assert!(
        !data.imported_by.is_empty(),
        "a.ts must have at least one reverse edge"
    );
    let importers: Vec<&str> = data.imported_by.iter().map(|e| e.path.as_str()).collect();
    assert!(
        importers.contains(&"src/b.ts"),
        "imported_by must contain src/b.ts, got: {importers:?}"
    );
}

#[test]
fn inspect_cli_is_test_file_false_for_non_test() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/utils.ts", "export const x = 1;");

    let result = build(&fs, &["/p/src/utils.ts"]);

    let (data, errors) = inspect_file("src/utils.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    assert!(!data.is_test_file, "utils.ts must not be a test file");
}

#[test]
fn inspect_cli_is_test_file_true_for_test_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/utils.test.ts", "test('works', () => {});");

    let result = build(&fs, &["/p/src/utils.test.ts"]);

    let (data, errors) = inspect_file("src/utils.test.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    assert!(data.is_test_file, "utils.test.ts must be a test file");
}

#[test]
fn inspect_cli_edge_kind_is_resolved_for_relative_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let (data, errors) = inspect_file("src/b.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    let edge = data
        .imports
        .iter()
        .find(|e| e.path == "src/a.ts")
        .expect("edge to src/a.ts must exist");
    assert_eq!(
        edge.kind, "Resolved",
        "relative import must have kind=Resolved"
    );
}

#[test]
fn inspect_cli_file_with_no_imports_has_empty_imports_list() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/leaf.ts", "export const leaf = 42;");

    let result = build(&fs, &["/p/src/leaf.ts"]);

    let (data, errors) = inspect_file("src/leaf.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    assert!(data.imports.is_empty(), "leaf.ts must have no imports");
    assert!(
        data.imported_by.is_empty(),
        "leaf.ts must have no importers in this graph"
    );
}

#[test]
fn inspect_cli_multiple_importers_all_listed_in_imported_by() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/shared.ts", "export const x = 1;");
    fs.add_file("/p/src/c1.ts", "import { x } from './shared';");
    fs.add_file("/p/src/c2.ts", "import { x } from './shared';");

    let result = build(&fs, &["/p/src/shared.ts", "/p/src/c1.ts", "/p/src/c2.ts"]);

    let (data, errors) = inspect_file("src/shared.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    let importers: Vec<&str> = data.imported_by.iter().map(|e| e.path.as_str()).collect();
    assert!(
        importers.contains(&"src/c1.ts"),
        "imported_by must include c1.ts"
    );
    assert!(
        importers.contains(&"src/c2.ts"),
        "imported_by must include c2.ts"
    );
}
