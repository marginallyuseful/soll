//! Tests for SollInner::get_graph.

use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

fn build(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _) = SollInner::build(input, fs);
    inner
}

#[test]
fn get_graph_returns_one_entry_per_built_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    fs.add_file("project/b.ts", "import { x } from './a';");
    let mut inner = build(&fs, "project", &["project/a.ts", "project/b.ts"]);

    let result = inner.get_graph(None, &fs);

    assert_eq!(result.len(), 2);
    // sorted by path → a.ts comes before b.ts
    assert_eq!(result[0].path, "a.ts");
    assert_eq!(result[1].path, "b.ts");
    // every entry is "ok" — no not_found arm in get_graph
    assert!(result.iter().all(|e| e.status == "ok"));
}

#[test]
fn get_graph_resolves_imports_using_built_graph() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import { greet } from './utils';");
    fs.add_file("project/utils.ts", "export function greet() {}");
    let mut inner = build(&fs, "project", &["project/index.ts", "project/utils.ts"]);

    let result = inner.get_graph(None, &fs);

    let index_entry = result.iter().find(|e| e.path == "index.ts").unwrap();
    assert_eq!(index_entry.imports.len(), 1);
    assert_eq!(index_entry.imports[0].specifier, "./utils");
    assert_eq!(
        index_entry.imports[0].resolved_path,
        Some("utils.ts".to_string())
    );
    assert_eq!(index_entry.imports[0].kind, "resolved");
}

#[test]
fn get_graph_with_no_extras_does_not_change_file_set() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);
    let before = inner.file_set.len();

    let _ = inner.get_graph(None, &fs);
    let _ = inner.get_graph(Some(vec![]), &fs);

    assert_eq!(inner.file_set.len(), before);
}

#[test]
fn get_graph_with_extras_already_in_graph_is_a_noop() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);
    let before = inner.file_set.len();

    let result = inner.get_graph(Some(vec!["a.ts".to_string()]), &fs);

    assert_eq!(inner.file_set.len(), before);
    assert_eq!(result.len(), 1);
}

#[test]
fn get_graph_with_new_extras_adds_them_to_the_graph() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    // Add an untracked file then ask get_graph to include it.
    fs.add_file("project/b.ts", "export const y = 2;");

    let result = inner.get_graph(Some(vec!["b.ts".to_string()]), &fs);

    // file_set now includes both files
    assert!(inner.file_set.contains("a.ts"));
    assert!(inner.file_set.contains("b.ts"));
    // result includes both
    assert_eq!(result.len(), 2);
    assert!(result.iter().any(|e| e.path == "b.ts"));
}

#[test]
fn get_graph_silently_drops_missing_extras() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);
    let before = inner.file_set.len();

    let result = inner.get_graph(
        Some(vec![
            "missing.ts".to_string(),
            "also-missing.ts".to_string(),
        ]),
        &fs,
    );

    // file_set unchanged — missing extras never reach rebuild
    assert_eq!(inner.file_set.len(), before);
    // result still contains the existing file
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].path, "a.ts");
}

#[test]
fn get_graph_returns_full_graph_not_just_extras() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    fs.add_file("project/b.ts", "export const y = 2;");
    let mut inner = build(&fs, "project", &["project/a.ts", "project/b.ts"]);

    // Add a new file and pass only it as extra
    fs.add_file("project/c.ts", "export const z = 3;");
    let result = inner.get_graph(Some(vec!["c.ts".to_string()]), &fs);

    // All three files come back, not just c.ts
    assert_eq!(result.len(), 3);
    let paths: Vec<&str> = result.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, vec!["a.ts", "b.ts", "c.ts"]);
}

#[test]
fn get_graph_marks_external_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import { useState } from 'react';");
    let mut inner = build(&fs, "project", &["project/index.ts"]);

    let result = inner.get_graph(None, &fs);

    let entry = result.iter().find(|e| e.path == "index.ts").unwrap();
    assert_eq!(entry.imports.len(), 1);
    assert_eq!(entry.imports[0].kind, "external");
    assert_eq!(entry.imports[0].external_package, Some("react".to_string()));
}

#[test]
fn get_graph_surfaces_re_export_named() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export { foo } from './foo';");
    fs.add_file("project/foo.ts", "export const foo = 1;");
    let mut inner = build(&fs, "project", &["project/index.ts", "project/foo.ts"]);

    let result = inner.get_graph(None, &fs);

    let entry = result.iter().find(|e| e.path == "index.ts").unwrap();
    assert_eq!(entry.exports.len(), 1);
    assert_eq!(entry.exports[0].kind, "re_export_named");
    assert_eq!(entry.exports[0].source, Some("./foo".to_string()));
}

#[test]
fn get_graph_per_entry_diagnostics_is_empty() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/index.ts"]);

    let result = inner.get_graph(None, &fs);

    // Per-entry diagnostics is intentionally empty in get_graph; aggregate
    // diagnostics live on get_graph_result().
    assert!(result.iter().all(|e| e.diagnostics.is_empty()));
}

#[test]
fn get_graph_returns_entries_sorted_by_path() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/zebra.ts", "export const z = 1;");
    fs.add_file("project/apple.ts", "export const a = 1;");
    fs.add_file("project/mango.ts", "export const m = 1;");
    let mut inner = build(
        &fs,
        "project",
        &["project/zebra.ts", "project/apple.ts", "project/mango.ts"],
    );

    let result = inner.get_graph(None, &fs);
    let paths: Vec<&str> = result.iter().map(|e| e.path.as_str()).collect();

    assert_eq!(paths, vec!["apple.ts", "mango.ts", "zebra.ts"]);
}
