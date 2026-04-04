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
    let (result, _timing) =
        FactsPipelineBuilder::new().build(&paths, Path::new("/p"), &topology, fs, None, None, None);
    result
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

#[test]
fn inspect_cli_symbol_level_import_symbols_contains_name() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const foo = 1;");
    fs.add_file("/p/src/b.ts", "import { foo } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let (data, errors) = inspect_file("src/b.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    let edge_to_a = data
        .imports
        .iter()
        .find(|e| e.path.ends_with("src/a.ts"))
        .expect("forward edge to src/a.ts must exist");

    assert!(
        edge_to_a.symbols.contains(&"foo".to_string()),
        "symbols must contain 'foo'; got {:?}",
        edge_to_a.symbols
    );
}

#[test]
fn inspect_cli_type_only_import_edge_has_type_only_kind() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export type Foo = string;");
    fs.add_file("/p/src/b.ts", "import type { Foo } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let (data, errors) = inspect_file("src/b.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    let edge_to_a = data
        .imports
        .iter()
        .find(|e| e.path.ends_with("src/a.ts"))
        .expect("forward edge to src/a.ts must exist");

    assert_eq!(
        edge_to_a.kind, "TypeOnly",
        "import type edge must have kind 'TypeOnly'; got '{}'",
        edge_to_a.kind
    );
}

#[test]
fn inspect_cli_diagnostics_present_data_still_returned_for_valid_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { x } from './nonexistent';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let (data, errors) = inspect_file("src/a.ts", Path::new("/p"), &result);

    assert!(
        errors.is_empty(),
        "inspect_file must return no errors for a valid file"
    );
    assert!(
        data.is_some(),
        "data must be present for a valid file even when build has diagnostics"
    );
}

// ── re-export edge and barrel flag tests ─────────────────────────────────────

#[test]
fn inspect_cli_reexport_named_creates_forward_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    fs.add_file("/p/src/index.ts", "export { x } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    let (data, errors) = inspect_file("src/index.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    let edge_to_a = data
        .imports
        .iter()
        .find(|e| e.path.ends_with("src/a.ts"))
        .expect("forward edge to src/a.ts must exist for named re-export");

    assert!(
        edge_to_a.symbols.contains(&"x".to_string()),
        "named re-export edge must carry symbol 'x'; got {:?}",
        edge_to_a.symbols
    );
}

#[test]
fn inspect_cli_reexport_wildcard_creates_forward_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    fs.add_file("/p/src/index.ts", "export * from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    let (data, errors) = inspect_file("src/index.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    let edge_to_a = data
        .imports
        .iter()
        .find(|e| e.path.ends_with("src/a.ts"))
        .expect("forward edge to src/a.ts must exist for wildcard re-export");

    assert!(
        edge_to_a.symbols.is_empty(),
        "wildcard re-export edge must have empty symbols; got {:?}",
        edge_to_a.symbols
    );
}

#[test]
fn inspect_cli_reexport_barrel_file_flagged_as_barrel() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    fs.add_file("/p/src/index.ts", "export { x } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    let (data, errors) = inspect_file("src/index.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    assert!(
        data.is_barrel,
        "pure re-export file must have is_barrel: true"
    );
}

#[test]
fn inspect_cli_reexport_non_barrel_not_flagged() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);

    let (data, errors) = inspect_file("src/a.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    assert!(
        !data.is_barrel,
        "file with local exports must have is_barrel: false"
    );
}

#[test]
fn inspect_cli_reexport_type_only_edge_kind() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export type T = string;");
    fs.add_file("/p/src/index.ts", "export type { T } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    let (data, errors) = inspect_file("src/index.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    let edge_to_a = data
        .imports
        .iter()
        .find(|e| e.path.ends_with("src/a.ts"))
        .expect("forward edge to src/a.ts must exist for type-only re-export");

    assert_eq!(
        edge_to_a.kind, "TypeOnly",
        "type-only re-export edge must have kind 'TypeOnly'; got '{}'",
        edge_to_a.kind
    );
}

#[test]
fn inspect_cli_cli_response_err_envelope_for_file_not_found() {
    use filescope_cli::output::CliResponse;

    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);

    let (data, errors) = inspect_file("src/does_not_exist.ts", Path::new("/p"), &result);
    assert!(data.is_none());
    assert!(!errors.is_empty());

    let response: CliResponse<filescope_cli::inspect::InspectData> = CliResponse::err(errors);
    let json = serde_json::to_value(&response).expect("must serialise");

    assert_eq!(json["ok"], false);
    assert!(json["data"].is_null());
    assert_eq!(json["errors"][0]["code"], "FILE_NOT_FOUND");
}
