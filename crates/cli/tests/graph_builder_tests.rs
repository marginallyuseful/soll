//! Integration tests for `graph_builder::build_graph`.
//!
//! All tests use [`MemoryFs`] so no disk I/O is required. File discovery via
//! git is bypassed by passing an explicit `files_override`.

use std::path::PathBuf;

use filescope_cli::graph_builder::{build_graph, GraphBuildOptions};
use filescope_core::config::FilescopeConfig;
use filescope_core::vfs::MemoryFs;
use filescope_facts::custom::registry::FactCollectorRegistry;

/// Builds a [`MemoryFs`] pre-populated with a pair of TypeScript files:
/// `src/a.ts` imports `./b` and `src/b.ts` exports a constant.
///
/// Returns (vfs, root, [a_path, b_path]).
fn two_file_vfs() -> (MemoryFs, PathBuf, Vec<PathBuf>) {
    let root = PathBuf::from("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/a.ts", "import { b } from './b';\n");
    fs.add_file("/project/src/b.ts", "export const b = 1;\n");
    let files = vec![root.join("src/a.ts"), root.join("src/b.ts")];
    (fs, root, files)
}

// ── happy-path: explicit files_override ──────────────────────────────────────

/// Verifies that `build_graph` with an explicit files_override returns a
/// [`GraphInput`] whose result graph contains both files.
#[test]
fn cli_graph_builder_explicit_files_populates_graph() {
    let (fs, root, files) = two_file_vfs();
    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    // Both source files should appear as graph nodes.
    assert_eq!(
        result.result.graph.node_count(),
        2,
        "graph should contain exactly two nodes"
    );
}

/// Verifies that the snapshot returned by `build_graph` contains the files
/// that were passed as `files_override`.
#[test]
fn cli_graph_builder_snapshot_contains_discovered_files() {
    let (fs, root, files) = two_file_vfs();
    let file_count = files.len();
    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    assert_eq!(
        result.snapshot.all_files.len(),
        file_count,
        "snapshot.all_files should match the explicit file list"
    );
}

/// Verifies that timing values are non-negative (i.e., all fields are valid u64
/// durations — they can be zero on fast machines but never underflow).
#[test]
fn cli_graph_builder_timing_non_negative() {
    let (fs, root, files) = two_file_vfs();
    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    // u64 cannot be negative, but we verify total_ms is a meaningful upper bound.
    let t = &result.timing;
    // listing_ms + topology_ms + build phases must be <= total_ms.
    assert!(
        t.total_ms >= t.listing_ms,
        "total_ms ({}) must be >= listing_ms ({})",
        t.total_ms,
        t.listing_ms
    );
}

/// Verifies that an empty files_override produces an empty graph without
/// returning an error.
#[test]
fn cli_graph_builder_empty_files_returns_empty_graph() {
    let root = PathBuf::from("/project");
    let fs = MemoryFs::new();

    let result = build_graph(
        &root,
        Some(vec![]),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph with no files must not fail");

    assert_eq!(
        result.result.graph.node_count(),
        0,
        "empty file list should produce a graph with zero nodes"
    );
}

/// Verifies that `build_graph` with an explicit files_override stores the
/// workspace root path in the returned [`GraphInput`].
#[test]
fn cli_graph_builder_root_matches_input() {
    let (fs, root, files) = two_file_vfs();
    let expected_root = root.clone();
    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    assert_eq!(
        result.root, expected_root,
        "GraphInput::root must equal the root passed to build_graph"
    );
}

/// Verifies that `build_graph` handles a single file without error and that
/// the graph contains exactly one node.
#[test]
fn cli_graph_builder_single_file_one_node() {
    let root = PathBuf::from("/project");
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/index.ts", "export const x = 42;\n");
    let files = vec![root.join("src/index.ts")];

    let result = build_graph(
        &root,
        Some(files),
        None,
        GraphBuildOptions {
            vfs: &fs,
            registry: FactCollectorRegistry::new(),
            cache: None,
            config: FilescopeConfig::default(),
        },
    )
    .expect("build_graph must not fail");

    assert_eq!(
        result.result.graph.node_count(),
        1,
        "single file should produce exactly one graph node"
    );
}
