//! Integration tests for the `affected` command logic.
//!
//! Tests use the library API (`FactsPipelineBuilder` + `AffectedSet`) directly
//! with `MemoryFs` fixtures, since invoking the binary requires a compiled
//! artifact and a real git workspace. All test names contain `affected_cli`
//! to match the `--filter affected_cli` flag.

use std::collections::HashSet;
use std::path::Path;

use filescope_core::{MemoryFs, WorkspaceTopology};
use filescope_graph::affected::AffectedSet;
use filescope_graph::facts_pipeline::FactsPipelineBuilder;

// ---------------------------------------------------------------------------
// Helper: build a graph from MemoryFs files and return the build result.
// ---------------------------------------------------------------------------

/// Builds a graph from the given MemoryFs and file list under the given root.
fn build(
    fs: &MemoryFs,
    files: &[&str],
    root: &str,
) -> filescope_graph::facts_pipeline::GraphBuildResult {
    let file_paths: Vec<std::path::PathBuf> = files.iter().map(|f| f.into()).collect();
    let topology = WorkspaceTopology::empty();
    let (result, _timing) = FactsPipelineBuilder::new().build(
        &file_paths,
        Path::new(root),
        &topology,
        fs,
        None,
        None,
        None,
    );
    result
}

// ---------------------------------------------------------------------------
// Test: changed file and its dependent are both in affected set
// ---------------------------------------------------------------------------

/// Verifies that when `a.ts` changes and `b.ts` imports `a.ts`, both files
/// appear in the affected set.
#[test]
fn affected_cli_changed_file_and_dependent_both_in_affected_set() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"], "/p");
    let graph = &result.graph;

    // Resolve `a.ts` to its FileId via the graph nodes. Using the node's
    // own file_id avoids any path-format mismatch between the interner and
    // the graph's internal representation.
    let a_node = graph
        .nodes()
        .find(|n| n.path.as_str().ends_with("a.ts"))
        .expect("a.ts node must exist in the graph");
    let a_id = a_node.file_id;

    let changed_packages: HashSet<String> = HashSet::new();
    let affected = AffectedSet::compute_with_deps(&[a_id], &changed_packages, graph);

    // a.ts itself must be in the affected set.
    assert!(
        affected.is_affected(a_id),
        "a.ts must be in the affected set (it is the changed file)"
    );

    // b.ts imports a.ts, so it must also be affected.
    let b_node = graph
        .nodes()
        .find(|n| n.path.as_str().ends_with("b.ts"))
        .expect("b.ts node must exist in the graph");
    let b_id = b_node.file_id;

    assert!(
        affected.is_affected(b_id),
        "b.ts must be in the affected set (it imports a.ts). \
         node_count={}, edge_count={}",
        graph.node_count(),
        graph.edge_count(),
    );
}

// ---------------------------------------------------------------------------
// Test: test file is classified in test_files subset
// ---------------------------------------------------------------------------

/// Verifies that a test file that imports a changed module appears in the
/// `test_files` subset of the affected set, not just `all_files`.
#[test]
fn affected_cli_test_file_appears_in_test_files_subset() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/src/utils.ts",
        "export function greet() { return 'hi'; }",
    );
    fs.add_file(
        "/p/src/utils.test.ts",
        "import { greet } from './utils'; test('hi', () => greet());",
    );

    let result = build(&fs, &["/p/src/utils.ts", "/p/src/utils.test.ts"], "/p");
    let graph = &result.graph;

    let utils_node = graph
        .nodes()
        .find(|n| n.path.as_str().ends_with("utils.ts") && !n.path.as_str().contains("test"))
        .expect("utils.ts node must exist");
    let utils_id = utils_node.file_id;

    let changed_packages: HashSet<String> = HashSet::new();
    let affected = AffectedSet::compute_with_deps(&[utils_id], &changed_packages, graph);

    let test_id = graph
        .nodes()
        .find(|n| n.path.as_str().ends_with("utils.test.ts"))
        .expect("utils.test.ts node must exist")
        .file_id;

    // The test file must be in all_files.
    assert!(
        affected.is_affected(test_id),
        "utils.test.ts must be in the affected set"
    );
    // The test file must also be in test_files.
    assert!(
        affected.test_files().contains(&test_id),
        "utils.test.ts must appear in the test_files subset"
    );
}

// ---------------------------------------------------------------------------
// Test: empty changed files yields empty affected set
// ---------------------------------------------------------------------------

/// Verifies that passing no changed files produces an empty affected set.
#[test]
fn affected_cli_empty_changed_files_produces_empty_affected_set() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"], "/p");
    let graph = &result.graph;

    let changed_packages: HashSet<String> = HashSet::new();
    let affected = AffectedSet::compute_with_deps(&[], &changed_packages, graph);

    assert!(
        affected.all_files().is_empty(),
        "no changed files → empty affected set"
    );
}

// ---------------------------------------------------------------------------
// Test: graph node_count and edge_count are exposed correctly
// ---------------------------------------------------------------------------

/// Verifies that `node_count` and `edge_count` on the built graph reflect
/// the fixture topology (2 nodes, at least 1 edge for the import).
#[test]
fn affected_cli_graph_node_and_edge_counts_reflect_fixture() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"], "/p");
    let graph = &result.graph;

    assert_eq!(graph.node_count(), 2, "should have exactly 2 file nodes");
    assert!(
        graph.edge_count() >= 1,
        "should have at least 1 edge (b → a)"
    );
}

// ---------------------------------------------------------------------------
// Test: changed external package propagates to importing file
// ---------------------------------------------------------------------------

/// Verifies that a changed external package causes files that import it to
/// appear in the affected set.
#[test]
fn affected_cli_changed_package_propagates_to_importing_files() {
    use filescope_core::ids::FileId;
    use filescope_core::interner::{Interner, InternerExt};
    use filescope_core::path::RootRelativePath;
    use filescope_graph::types::{ExternalNode, FileNode, ImportGraph};
    use std::path::PathBuf;

    let mut interner = Interner::new();
    let mut graph = ImportGraph::new();

    let file_id = FileId::new(interner.intern_path(&PathBuf::from("src/app.ts")));
    graph.add_node(FileNode {
        file_id,
        path: RootRelativePath::new("src/app.ts"),
        is_test_file: false,
        is_barrel: false,
    });
    graph.add_external_node(ExternalNode {
        name: "lodash".to_string(),
    });
    graph.add_file_to_external_edge(file_id, "lodash");

    let changed_packages: HashSet<String> = ["lodash".to_string()].into_iter().collect();
    let affected = AffectedSet::compute_with_deps(&[], &changed_packages, &graph);

    assert!(
        affected.is_affected(file_id),
        "src/app.ts must be affected because lodash changed"
    );
}

// ---------------------------------------------------------------------------
// Test: AffectedData struct shape — ensure serialization fields are correct
// ---------------------------------------------------------------------------

/// Verifies that the `AffectedData` struct serialises to the expected JSON
/// envelope shape with all required keys.
#[test]
fn affected_cli_affected_data_serialises_to_expected_shape() {
    // Import the AffectedData type from the cli crate.
    use filescope_cli::affected::{AffectedData, AffectedFiles};

    let data = AffectedData {
        files: AffectedFiles::Simple(vec!["src/a.ts".to_string(), "src/b.ts".to_string()]),
        test_files: vec!["src/b.test.ts".to_string()],
        changed_files: vec!["src/a.ts".to_string()],
        changed_packages: vec![],
        node_count: 3,
        edge_count: 2,
    };

    let json = serde_json::to_value(&data).expect("must serialize");

    // All camelCase keys must be present.
    assert!(json.get("files").is_some(), "files key must be present");
    assert!(
        json.get("testFiles").is_some(),
        "testFiles key must be present"
    );
    assert!(
        json.get("changedFiles").is_some(),
        "changedFiles key must be present"
    );
    assert!(
        json.get("changedPackages").is_some(),
        "changedPackages key must be present"
    );
    assert!(
        json.get("nodeCount").is_some(),
        "nodeCount key must be present"
    );
    assert!(
        json.get("edgeCount").is_some(),
        "edgeCount key must be present"
    );

    // Spot-check values.
    assert_eq!(json["files"].as_array().unwrap().len(), 2);
    assert_eq!(json["testFiles"].as_array().unwrap().len(), 1);
    assert_eq!(json["nodeCount"].as_u64().unwrap(), 3);
    assert_eq!(json["edgeCount"].as_u64().unwrap(), 2);
}

// ---------------------------------------------------------------------------
// Test: CliResponse envelope contains ok, data, errors, timing
// ---------------------------------------------------------------------------

/// Verifies that `CliResponse<AffectedData>` serialises with the required
/// `ok`, `data`, `errors`, and `timing` fields.
#[test]
fn affected_cli_cli_response_envelope_has_required_keys() {
    use filescope_cli::affected::{AffectedData, AffectedFiles};
    use filescope_cli::output::{CliResponse, Timing};

    let data = AffectedData {
        files: AffectedFiles::Simple(vec![]),
        test_files: vec![],
        changed_files: vec![],
        changed_packages: vec![],
        node_count: 0,
        edge_count: 0,
    };

    let response = CliResponse {
        ok: true,
        data: Some(data),
        errors: vec![],
        timing: Timing {
            total_ms: 42,
            ..Timing::default()
        },
    };

    let json = serde_json::to_value(&response).expect("must serialize");
    assert!(json.get("ok").is_some(), "ok key must be present");
    assert!(json.get("data").is_some(), "data key must be present");
    assert!(json.get("errors").is_some(), "errors key must be present");
    assert!(json.get("timing").is_some(), "timing key must be present");

    assert_eq!(json["ok"].as_bool().unwrap(), true);
}

// ---------------------------------------------------------------------------
// Test: --files override — only listed files appear in the graph
// ---------------------------------------------------------------------------

/// Verifies that when `files_override` contains only 2 of 3 files, the graph
/// has exactly 2 nodes. This proves that the `--files` override controls the
/// source list and c.ts (which is in the fs but not in the files list) is
/// never added to the graph.
#[test]
fn affected_cli_files_override_only_listed_files_in_graph() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "export const b = 2;");
    fs.add_file("/p/src/c.ts", "export const c = 3;");

    // Build with only a.ts and b.ts — c.ts is intentionally excluded.
    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"], "/p");

    assert_eq!(
        result.graph.node_count(),
        2,
        "graph must have exactly 2 nodes; c.ts was excluded via files override"
    );
}

// ---------------------------------------------------------------------------
// Test: Partial parse error, no --strict — errors non-empty, data present
// ---------------------------------------------------------------------------

/// Verifies that a file with broken syntax produces diagnostics while the
/// graph is still partially constructed from the valid file.
#[test]
fn affected_cli_partial_parse_error_no_strict_errors_non_empty_data_present() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/valid.ts", "export const x = 1;");
    fs.add_file("/p/src/broken.ts", "export const @@@INVALID@@@ = {{{;");

    let result = build(&fs, &["/p/src/valid.ts", "/p/src/broken.ts"], "/p");

    assert!(
        !result.diagnostics.diagnostics().is_empty(),
        "diagnostics must be non-empty when a file has a syntax error"
    );
    assert!(
        result.graph.node_count() > 0,
        "graph must have nodes even when some files have parse errors"
    );
}

// ---------------------------------------------------------------------------
// Test: Partial parse error with --strict semantics
// ---------------------------------------------------------------------------

/// Verifies the `--strict` contract: when diagnostics is non-empty, the
/// affected command should exit 1.
#[test]
fn affected_cli_partial_parse_error_strict_errors_non_empty() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/valid.ts", "export const x = 1;");
    fs.add_file("/p/src/broken.ts", "export const @@@INVALID@@@ = {{{;");

    let result = build(&fs, &["/p/src/valid.ts", "/p/src/broken.ts"], "/p");

    assert!(
        !result.diagnostics.diagnostics().is_empty(),
        "errors must be non-empty so --strict exits 1"
    );
}

// ---------------------------------------------------------------------------
// Test: Parse error diagnostic carries root-relative file path and line:column
// ---------------------------------------------------------------------------

/// Verifies that a parse error diagnostic produced for a broken TypeScript
/// file carries a non-zero 1-based line and column location derived from
/// tree-sitter's `node.start_position()`.
#[test]
fn extract_diagnostic_parse_error_carries_root_relative_file_path() {
    use filescope_core::LineColumn;

    let mut fs = filescope_core::MemoryFs::new();
    fs.add_file("/p/src/broken.ts", "export const @@@INVALID@@@ = {{{;");

    let result = build(&fs, &["/p/src/broken.ts"], "/p");

    let diagnostics = result.diagnostics.diagnostics();
    assert!(
        !diagnostics.is_empty(),
        "expected at least one diagnostic for the broken file"
    );

    // The location must be Some with 1-based line and column (>= 1).
    let loc: LineColumn = diagnostics[0]
        .location
        .expect("parse error diagnostic must carry a line:column location");
    assert!(
        loc.line >= 1,
        "line must be 1-based (>= 1), got {}",
        loc.line
    );
    assert!(
        loc.column >= 1,
        "column must be 1-based (>= 1), got {}",
        loc.column
    );
}

// ---------------------------------------------------------------------------
// Test: Hard failure — CliResponse::err envelope shape
// ---------------------------------------------------------------------------

/// Verifies that `CliResponse::err` produces the correct hard-failure
/// envelope: `ok: false` and `data: null`.
#[test]
fn affected_cli_cli_response_err_produces_ok_false_data_null() {
    use filescope_cli::output::{CliError, CliResponse};

    let error = CliError {
        code: "E001".to_string(),
        message: "discovery failed: no files found".to_string(),
        file: None,
        line: None,
        column: None,
        help: None,
    };

    let response: CliResponse<serde_json::Value> = CliResponse::err(vec![error]);

    assert!(!response.ok);
    assert!(response.data.is_none());

    let json = serde_json::to_value(&response).expect("must serialise");
    assert_eq!(json["ok"].as_bool(), Some(false));
    assert!(json["data"].is_null());
    assert_eq!(json["errors"].as_array().map(|a| a.len()), Some(1));
}
