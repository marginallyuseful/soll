/// Tests for napi crate VFS wiring.
///
/// Covers:
/// - VFS-007: build_graph_inner uses OsFs by default (existing behavior preserved)
///
/// These tests verify that the napi layer correctly constructs and passes
/// an OsFs to the underlying graph builder.
use filescope_napi::graph_api::{build_graph_inner, BuildGraphInput};

#[test]
fn vfs_napi_build_graph_inner_uses_osfs() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("index.ts");
    std::fs::write(&file_path, "export const x = 1;").unwrap();

    let input = BuildGraphInput {
        root: dir.path().to_string_lossy().to_string(),
        files: vec![file_path.to_string_lossy().to_string()],
        test_pattern: None,
    };

    let result = build_graph_inner(input);
    assert_eq!(result.file_count, 1);
    assert_eq!(result.edge_count, 0);
}
