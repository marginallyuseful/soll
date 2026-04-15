//! Tests for BFS traversal with structural filtering.

use std::path::Path;

use soll_cli_inspect::output::{FilterPredicate, StructuralFilter};
use soll_cli_inspect::traverse::traverse;
use soll_core::{MemoryFs, WorkspaceTopology};
use soll_graph::facts_pipeline::{FactsPipelineBuilder, PipelineInput};
use soll_graph::reducer::cache::ReducerCache;
use std::path::PathBuf;

/// Build a graph from in-memory TS files rooted at `/p`.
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

#[test]
fn traverse_single_file_returns_just_root() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let subgraph = traverse("src/a.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    assert_eq!(subgraph.nodes.len(), 1);
    assert_eq!(subgraph.nodes[0].0, "src/a.ts");
    assert!(subgraph.edges.is_empty());
}

#[test]
fn traverse_forward_finds_transitive_dependencies() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file(
        "/p/src/b.ts",
        "import { a } from './a';\nexport const b = a;",
    );
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);

    // Inspect b.ts: forward should find a.ts, reverse should find c.ts
    let subgraph = traverse("src/b.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    let paths: Vec<&str> = subgraph.nodes.iter().map(|n| n.0.as_str()).collect();
    assert!(
        paths.contains(&"src/a.ts"),
        "must find transitive dependency a.ts"
    );
    assert!(paths.contains(&"src/b.ts"), "must include root b.ts");
    assert!(
        paths.contains(&"src/c.ts"),
        "must find transitive dependent c.ts"
    );
}

#[test]
fn traverse_reverse_finds_transitive_dependents() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file(
        "/p/src/b.ts",
        "import { a } from './a';\nexport const b = a;",
    );
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);

    // Inspect a.ts: reverse BFS should find b.ts and c.ts
    let subgraph = traverse("src/a.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    let paths: Vec<&str> = subgraph.nodes.iter().map(|n| n.0.as_str()).collect();
    assert!(
        paths.contains(&"src/b.ts"),
        "must find direct dependent b.ts"
    );
    assert!(
        paths.contains(&"src/c.ts"),
        "must find transitive dependent c.ts"
    );
}

#[test]
fn traverse_deduplicates_nodes_reachable_from_both_directions() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file(
        "/p/src/b.ts",
        "import { a } from './a';\nexport const b = a;",
    );
    fs.add_file("/p/src/c.ts", "import { b } from './b';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts", "/p/src/c.ts"]);

    let subgraph = traverse("src/b.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    // b.ts should appear exactly once even though it's reachable from both BFS passes
    let b_count = subgraph.nodes.iter().filter(|n| n.0 == "src/b.ts").count();
    assert_eq!(b_count, 1, "root node must appear exactly once");
}

#[test]
fn traverse_cycle_terminates() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "/p/src/a.ts",
        "import { b } from './b';\nexport const a = 1;",
    );
    fs.add_file(
        "/p/src/b.ts",
        "import { a } from './a';\nexport const b = 1;",
    );

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let subgraph = traverse("src/a.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    // Both nodes reachable, no infinite loop
    assert_eq!(subgraph.nodes.len(), 2);
}

#[test]
fn traverse_structural_exclude_prunes_type_only_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/types.ts", "export type Foo = string;");
    fs.add_file(
        "/p/src/a.ts",
        "import type { Foo } from './types';\nexport const a: Foo = 'x';",
    );

    let result = build(&fs, &["/p/src/types.ts", "/p/src/a.ts"]);

    let filter = StructuralFilter::Exclude(vec![FilterPredicate {
        field: "kind".to_string(),
        value: "TypeOnly".to_string(),
    }]);
    let subgraph = traverse("src/a.ts", Path::new("/p"), &result, &filter).expect("must find file");

    // types.ts should be pruned because the only edge to it is TypeOnly
    let paths: Vec<&str> = subgraph.nodes.iter().map(|n| n.0.as_str()).collect();
    assert!(
        !paths.contains(&"src/types.ts"),
        "type-only dependency must be pruned"
    );
}

#[test]
fn traverse_structural_include_keeps_only_matching_edges() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");
    fs.add_file("/p/src/b.ts", "import type { a } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let filter = StructuralFilter::Include(vec![FilterPredicate {
        field: "kind".to_string(),
        value: "Resolved".to_string(),
    }]);
    let subgraph = traverse("src/b.ts", Path::new("/p"), &result, &filter).expect("must find file");

    // Only b.ts should remain -- the edge to a.ts is TypeOnly, not Resolved
    assert_eq!(subgraph.nodes.len(), 1);
    assert_eq!(subgraph.nodes[0].0, "src/b.ts");
}

#[test]
fn traverse_unknown_file_returns_none() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const a = 1;");

    let result = build(&fs, &["/p/src/a.ts"]);
    let subgraph = traverse(
        "src/missing.ts",
        Path::new("/p"),
        &result,
        &StructuralFilter::All,
    );

    assert!(subgraph.is_none(), "unknown file must return None");
}

#[test]
fn traverse_collects_edges_with_metadata() {
    let mut fs = MemoryFs::new();
    fs.add_file("/p/src/a.ts", "export const foo = 1;");
    fs.add_file("/p/src/b.ts", "import { foo } from './a';");

    let result = build(&fs, &["/p/src/a.ts", "/p/src/b.ts"]);

    let subgraph = traverse("src/b.ts", Path::new("/p"), &result, &StructuralFilter::All)
        .expect("must find file");

    assert!(!subgraph.edges.is_empty(), "must have at least one edge");
    let edge = &subgraph.edges[0];
    assert_eq!(edge.1, "src/b.ts"); // from
    assert_eq!(edge.2, "src/a.ts"); // to
}
