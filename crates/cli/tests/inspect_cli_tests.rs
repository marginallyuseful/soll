//! Integration tests for the `soll inspect` sub-command logic.
//!
//! Tests operate directly on the library API (`inspect_file`) with in-memory
//! filesystems so they run without the real filesystem and produce
//! deterministic results.

use std::path::{Path, PathBuf};

use soll_cli::inspect::inspect_file;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;

// ── helpers ──────────────────────────────────────────────────────────────────

/// Build a graph with the given MemoryFs fixtures rooted at `/p`.
fn build(fs: &MemoryFs, files: &[&str]) -> soll_graph::facts_pipeline::GraphBuildResult {
    let paths: Vec<PathBuf> = files.iter().map(|s| PathBuf::from(s)).collect();
    let topology = WorkspaceTopology::empty();
    let input = PipelineInput {
        files: &paths,
        root: Path::new("/p"),
        topology: &topology,
        vfs: fs,
        file_set: None,
        extension_index: None,
        cache_validator: None,
        index_sizes: None,
        blob_cache: None,
        resolved_manifest: None,
        source_hash: None,
    };
    let (result, _timing) = FactsPipelineBuilder::new().build(&input, &mut ReducerCache::new());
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
    use soll_cli::output::CliResponse;

    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);

    let (data, errors) = inspect_file("src/does_not_exist.ts", Path::new("/p"), &result);
    assert!(data.is_none());
    assert!(!errors.is_empty());

    let response: CliResponse<soll_cli::inspect::InspectData> = CliResponse::err(errors);
    let json = serde_json::to_value(&response).expect("must serialise");

    assert_eq!(json["ok"], false);
    assert!(json["data"].is_null());
    assert_eq!(json["errors"][0]["code"], "FILE_NOT_FOUND");
}

#[test]
fn inspect_cli_reexport_target_has_barrel_in_imported_by() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    fs.add_file("/p/src/index.ts", "export { x } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    // Inspect the TARGET file (a.ts) — not the barrel.
    let (data, errors) = inspect_file("src/a.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    let barrel_edge = data
        .imported_by
        .iter()
        .find(|e| e.path.ends_with("src/index.ts"));

    assert!(
        barrel_edge.is_some(),
        "barrel file (index.ts) must appear in imported_by for the re-exported file; got {:?}",
        data.imported_by
    );
}

#[test]
fn inspect_cli_import_then_reexport_target_has_barrel_in_imported_by() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    // Pattern: import then re-export (no `from` clause on the export)
    fs.add_file("/p/src/index.ts", "import { x } from './a';\nexport { x };");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    let (data, errors) = inspect_file("src/a.ts", Path::new("/p"), &result);
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    let barrel_edge = data
        .imported_by
        .iter()
        .find(|e| e.path.ends_with("src/index.ts"));

    assert!(
        barrel_edge.is_some(),
        "index.ts (import+re-export) must appear in imported_by; got {:?}",
        data.imported_by
    );
}

#[test]
fn inspect_cli_reexport_multiline_creates_forward_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;\nexport const y = 2;");
    fs.add_file("/p/src/index.ts", "export {\n  x,\n  y,\n} from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    let (data, _) = inspect_file("src/index.ts", Path::new("/p"), &result);
    let data = data.expect("data must be present");

    let edge = data.imports.iter().find(|e| e.path.ends_with("src/a.ts"));
    assert!(
        edge.is_some(),
        "multiline re-export must create forward edge; got {:?}",
        data.imports
    );
}

#[test]
fn inspect_cli_reexport_multiple_with_multiline_creates_all_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/src/s3-pointer.ts",
        "export const S3Pointer = 1;\nexport const S3PointerSchema = 2;\nexport const isS3Pointer = 3;\nexport const resolveS3Pointer = 4;",
    );
    fs.add_file(
        "/p/src/subscribe-to-github-events.ts",
        "export const subscribeToGithubEvents = 1;\nexport type GitHubEventBridgeEvent = {};\nexport type GitHubEventHandler = {};\nexport type SQSRecordMetadata = {};\nexport type SubscribeToGithubEventsOptions = {};",
    );
    // Exact content from the real index.ts
    fs.add_file(
        "/p/src/index.ts",
        "export { S3Pointer, S3PointerSchema, isS3Pointer, resolveS3Pointer } from './s3-pointer';\nexport {\n  subscribeToGithubEvents,\n  GitHubEventBridgeEvent,\n  GitHubEventHandler,\n  SQSRecordMetadata,\n  SubscribeToGithubEventsOptions,\n} from './subscribe-to-github-events';\nexport type { Logger } from '@aws-lambda-powertools/logger';\n",
    );

    let result = build(
        &fs,
        &[
            "/p/src/s3-pointer.ts",
            "/p/src/subscribe-to-github-events.ts",
            "/p/src/index.ts",
        ],
    );

    let (data, _) = inspect_file("src/index.ts", Path::new("/p"), &result);
    let data = data.expect("data must be present");

    let edge_s3 = data
        .imports
        .iter()
        .find(|e| e.path.ends_with("s3-pointer.ts"));
    assert!(
        edge_s3.is_some(),
        "edge to s3-pointer.ts must exist; got {:?}",
        data.imports
    );

    let edge_sub = data
        .imports
        .iter()
        .find(|e| e.path.ends_with("subscribe-to-github-events.ts"));
    assert!(
        edge_sub.is_some(),
        "edge to subscribe-to-github-events.ts must exist; got {:?}",
        data.imports
    );
}

#[test]
fn inspect_cli_two_single_line_reexports() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    fs.add_file("/p/src/b.ts", "export const y = 1;");
    fs.add_file(
        "/p/src/index.ts",
        "export { x } from './a';\nexport { y } from './b';\n",
    );

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/index.ts"]);

    let (data, _) = inspect_file("src/index.ts", Path::new("/p"), &result);
    let data = data.expect("data must be present");

    let edge_a = data.imports.iter().find(|e| e.path.ends_with("a.ts"));
    let edge_b = data.imports.iter().find(|e| e.path.ends_with("b.ts"));
    assert!(
        edge_a.is_some(),
        "edge to a.ts must exist; got {:?}",
        data.imports
    );
    assert!(
        edge_b.is_some(),
        "edge to b.ts must exist; got {:?}",
        data.imports
    );
}
