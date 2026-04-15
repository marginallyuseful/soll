//! Integration tests for the `soll inspect` sub-command.
//!
//! Tests the new transitive inspect API from `soll_cli_inspect`.

use std::path::{Path, PathBuf};

use soll_cli_inspect::inspect;
use soll_cli_inspect::output::InspectOptions;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;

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

fn default_options() -> InspectOptions {
    InspectOptions::default()
}

#[test]
fn inspect_cli_unknown_file_returns_file_not_found_error() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let (data, errors) = inspect(
        "src/missing.ts",
        Path::new("/p"),
        &result,
        &default_options(),
    );

    assert!(data.is_none());
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "FILE_NOT_FOUND");
}

#[test]
fn inspect_cli_known_file_returns_ok_with_data() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let (data, errors) = inspect("src/a.ts", Path::new("/p"), &result, &default_options());

    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    assert_eq!(data.root, "src/a.ts");
}

#[test]
fn inspect_cli_transitive_finds_full_chain() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file(
        "/p/src/b.ts",
        "import { a } from './a';\nexport const b = a;",
    );
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);
    let (data, errors) = inspect("src/b.ts", Path::new("/p"), &result, &default_options());

    assert!(errors.is_empty());
    let data = data.expect("data must be present");
    let paths: Vec<&str> = data.nodes.iter().map(|n| n.path.as_str()).collect();
    assert!(paths.contains(&"src/a.ts"));
    assert!(paths.contains(&"src/b.ts"));
    assert!(paths.contains(&"src/c.ts"));
}

#[test]
fn inspect_cli_edge_carries_symbols() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const foo = 1;");
    fs.add_file("/p/src/b.ts", "import { foo } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);
    let (data, _) = inspect("src/b.ts", Path::new("/p"), &result, &default_options());

    let data = data.expect("data must be present");
    let edge_to_a = data
        .edges
        .iter()
        .find(|e| e.to == "src/a.ts")
        .expect("edge to a.ts");
    assert!(edge_to_a.symbols.contains(&"foo".to_string()));
}

#[test]
fn inspect_cli_error_for_file_not_found() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let (data, errors) = inspect(
        "src/missing.ts",
        Path::new("/p"),
        &result,
        &default_options(),
    );

    assert!(data.is_none());
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "FILE_NOT_FOUND");
}

#[test]
fn inspect_cli_reexport_target_has_barrel_in_imported_by() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    fs.add_file("/p/src/index.ts", "export { x } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    // Inspect the TARGET file (a.ts) — not the barrel.
    let (data, errors) = inspect("src/a.ts", Path::new("/p"), &result, &default_options());
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    // In the new edge model, "imported_by" for a.ts means edges where to == "src/a.ts"
    let barrel_edge = data
        .edges
        .iter()
        .find(|e| e.to.ends_with("src/a.ts") && e.from.ends_with("src/index.ts"));

    assert!(
        barrel_edge.is_some(),
        "barrel file (index.ts) must appear as importer of re-exported file; got {:?}",
        data.edges
    );
}

#[test]
fn inspect_cli_import_then_reexport_target_has_barrel_in_imported_by() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    // Pattern: import then re-export (no `from` clause on the export)
    fs.add_file("/p/src/index.ts", "import { x } from './a';\nexport { x };");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    let (data, errors) = inspect("src/a.ts", Path::new("/p"), &result, &default_options());
    assert!(errors.is_empty());
    let data = data.expect("data must be present");

    let barrel_edge = data
        .edges
        .iter()
        .find(|e| e.to.ends_with("src/a.ts") && e.from.ends_with("src/index.ts"));

    assert!(
        barrel_edge.is_some(),
        "index.ts (import+re-export) must appear as importer; got {:?}",
        data.edges
    );
}

#[test]
fn inspect_cli_reexport_multiline_creates_forward_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;\nexport const y = 2;");
    fs.add_file("/p/src/index.ts", "export {\n  x,\n  y,\n} from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);

    let (data, _) = inspect("src/index.ts", Path::new("/p"), &result, &default_options());
    let data = data.expect("data must be present");

    let edge = data
        .edges
        .iter()
        .find(|e| e.from.ends_with("src/index.ts") && e.to.ends_with("src/a.ts"));
    assert!(
        edge.is_some(),
        "multiline re-export must create forward edge; got {:?}",
        data.edges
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

    let (data, _) = inspect("src/index.ts", Path::new("/p"), &result, &default_options());
    let data = data.expect("data must be present");

    let edge_s3 = data
        .edges
        .iter()
        .find(|e| e.from.ends_with("src/index.ts") && e.to.ends_with("s3-pointer.ts"));
    assert!(
        edge_s3.is_some(),
        "edge to s3-pointer.ts must exist; got {:?}",
        data.edges
    );

    let edge_sub = data
        .edges
        .iter()
        .find(|e| {
            e.from.ends_with("src/index.ts")
                && e.to.ends_with("subscribe-to-github-events.ts")
        });
    assert!(
        edge_sub.is_some(),
        "edge to subscribe-to-github-events.ts must exist; got {:?}",
        data.edges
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

    let (data, _) = inspect("src/index.ts", Path::new("/p"), &result, &default_options());
    let data = data.expect("data must be present");

    let edge_a = data
        .edges
        .iter()
        .find(|e| e.from.ends_with("src/index.ts") && e.to.ends_with("a.ts"));
    let edge_b = data
        .edges
        .iter()
        .find(|e| e.from.ends_with("src/index.ts") && e.to.ends_with("b.ts"));
    assert!(
        edge_a.is_some(),
        "edge to a.ts must exist; got {:?}",
        data.edges
    );
    assert!(
        edge_b.is_some(),
        "edge to b.ts must exist; got {:?}",
        data.edges
    );
}
