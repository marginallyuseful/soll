//! Tests for the public inspect() API.

use std::path::Path;

use soll_cli_inspect::inspect;
use soll_cli_inspect::output::{DisplayFilter, InspectOptions, StructuralFilter};
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use std::path::PathBuf;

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
fn inspect_returns_data_for_known_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let options = default_options();
    let (data, errors) = inspect("src/a.ts", Path::new("/p"), &result, &options);

    assert!(errors.is_empty());
    let data = data.expect("must have data");
    assert_eq!(data.root, "src/a.ts");
    assert_eq!(data.node_count, 1);
    assert_eq!(data.edge_count, 0);
}

#[test]
fn inspect_returns_error_for_unknown_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let options = default_options();
    let (data, errors) = inspect("src/missing.ts", Path::new("/p"), &result, &options);

    assert!(data.is_none());
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "FILE_NOT_FOUND");
}

#[test]
fn inspect_transitive_chain_returns_all_nodes_and_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file(
        "/p/src/b.ts",
        "import { a } from './a';\nexport const b = a;",
    );
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);
    let options = default_options();
    let (data, errors) = inspect("src/b.ts", Path::new("/p"), &result, &options);

    assert!(errors.is_empty());
    let data = data.expect("must have data");
    assert_eq!(data.root, "src/b.ts");
    assert_eq!(data.node_count, 3);
    assert!(
        data.edge_count >= 2,
        "must have at least 2 edges (b->a, c->b)"
    );

    let paths: Vec<&str> = data.nodes.iter().map(|n| n.path.as_str()).collect();
    assert!(paths.contains(&"src/a.ts"));
    assert!(paths.contains(&"src/b.ts"));
    assert!(paths.contains(&"src/c.ts"));
}

#[test]
fn inspect_applies_display_filter_to_annotations() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const x = 1;");
    fs.add_file("/p/src/index.ts", "export { x } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/index.ts"]);
    let options = InspectOptions {
        display_filter: DisplayFilter::Hide(vec!["barrel".to_string()]),
        ..Default::default()
    };
    let (data, _) = inspect("src/index.ts", Path::new("/p"), &result, &options);
    let data = data.expect("must have data");

    for node in &data.nodes {
        assert!(
            !node.annotations.contains_key("barrel"),
            "barrel annotation must be hidden for {}",
            node.path
        );
    }
}

#[test]
fn inspect_applies_structural_filter() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/types.ts", "export type Foo = string;");
    fs.add_file(
        "/p/src/a.ts",
        "import type { Foo } from './types';\nexport const a: Foo = 'x';",
    );

    let result = build(&fs, &["/p/src/types.ts", "/p/src/a.ts"]);
    let options = InspectOptions {
        structural_filter: StructuralFilter::Exclude(vec![
            soll_cli_inspect::output::FilterPredicate {
                field: "kind".to_string(),
                value: "TypeOnly".to_string(),
            },
        ]),
        ..Default::default()
    };
    let (data, _) = inspect("src/a.ts", Path::new("/p"), &result, &options);
    let data = data.expect("must have data");

    let paths: Vec<&str> = data.nodes.iter().map(|n| n.path.as_str()).collect();
    assert!(
        !paths.contains(&"src/types.ts"),
        "type-only dep must be pruned"
    );
}

#[test]
fn inspect_data_serializes_correctly() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let options = default_options();
    let (data, errors) = inspect("src/a.ts", Path::new("/p"), &result, &options);

    assert!(errors.is_empty());
    let data = data.expect("must have data");
    let json = serde_json::to_value(&data).expect("must serialize");

    assert_eq!(json["root"], "src/a.ts");
    assert!(json["nodes"].is_array());
    assert!(json["edges"].is_array());
    assert!(json["nodeCount"].is_number());
    assert!(json["edgeCount"].is_number());
}
