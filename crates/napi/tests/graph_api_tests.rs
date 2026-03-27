use std::path::PathBuf;

use filescope_napi::graph_api::{build_graph_inner, BuildGraphInput};

/// Helper: create a temp dir with TypeScript files.
fn write_file(dir: &std::path::Path, name: &str, content: &str) -> PathBuf {
    let path = dir.join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, content).unwrap();
    path
}

#[test]
fn napi_build_graph_empty_file_list() {
    let result = build_graph_inner(BuildGraphInput {
        root: "/tmp".to_string(),
        files: vec![],
        test_pattern: None,
    });

    assert_eq!(result.file_count, 0);
    assert_eq!(result.edge_count, 0);
    assert!(result.diagnostics.is_empty());
}

#[test]
fn napi_build_graph_single_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(dir.path(), "index.ts", "export const x = 1;");

    let result = build_graph_inner(BuildGraphInput {
        root: dir.path().to_string_lossy().to_string(),
        files: vec![file.to_string_lossy().to_string()],
        test_pattern: None,
    });

    assert_eq!(result.file_count, 1);
    assert_eq!(result.edge_count, 0);
}

#[test]
fn napi_build_graph_two_files_with_import() {
    let dir = tempfile::tempdir().unwrap();
    let utils = write_file(dir.path(), "utils.ts", "export function format() {}");
    let app = write_file(
        dir.path(),
        "app.ts",
        &format!("import {{ format }} from '{}';", utils.to_string_lossy()),
    );

    let result = build_graph_inner(BuildGraphInput {
        root: dir.path().to_string_lossy().to_string(),
        files: vec![
            app.to_string_lossy().to_string(),
            utils.to_string_lossy().to_string(),
        ],
        test_pattern: None,
    });

    assert_eq!(result.file_count, 2);
    // Import may fail to resolve (absolute path in specifier) — but we get 2 nodes
    // The point is no panic and correct node count
}

#[test]
fn napi_build_graph_unresolvable_import_produces_diagnostic() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_file(
        dir.path(),
        "broken.ts",
        "import { foo } from './nonexistent';",
    );

    let result = build_graph_inner(BuildGraphInput {
        root: dir.path().to_string_lossy().to_string(),
        files: vec![file.to_string_lossy().to_string()],
        test_pattern: None,
    });

    assert_eq!(result.file_count, 1);
    assert!(!result.diagnostics.is_empty());
}

#[test]
fn napi_build_graph_returns_counts() {
    let dir = tempfile::tempdir().unwrap();
    let a = write_file(dir.path(), "a.ts", "export const a = 1;");
    let b = write_file(dir.path(), "b.ts", "export const b = 2;");
    let c = write_file(dir.path(), "c.ts", "export const c = 3;");

    let result = build_graph_inner(BuildGraphInput {
        root: dir.path().to_string_lossy().to_string(),
        files: vec![
            a.to_string_lossy().to_string(),
            b.to_string_lossy().to_string(),
            c.to_string_lossy().to_string(),
        ],
        test_pattern: None,
    });

    assert_eq!(result.file_count, 3);
    assert_eq!(result.edge_count, 0);
}
