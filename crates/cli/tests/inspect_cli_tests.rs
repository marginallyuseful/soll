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
