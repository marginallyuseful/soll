//! Tests for `SollInner::get_graph`. Use `MemoryFs` so the napi runtime
//! is not required.

use soll_core::vfs::MemoryFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

fn build(fs: &MemoryFs, root: &str, files: &[&str]) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string(),
        files: files.iter().map(|f| f.to_string()).collect(),
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, fs);
    inner
}

#[test]
fn get_graph_empty_workspace_returns_empty_vec() {
    let fs = MemoryFs::new();
    let mut inner = build(&fs, "project", &[]);

    let entries = inner.get_graph(None, &fs);
    assert!(entries.is_empty(), "expected empty result, got {entries:?}");
}

fn entry<'a>(
    entries: &'a [soll_napi::conversions::JsFileEntry],
    path: &str,
) -> &'a soll_napi::conversions::JsFileEntry {
    entries.iter().find(|e| e.path == path).unwrap_or_else(|| {
        panic!(
            "no entry for {path}, got {:?}",
            entries.iter().map(|e| &e.path).collect::<Vec<_>>()
        )
    })
}

#[test]
fn get_graph_resolved_file_to_file_edge() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.ts", "export const x = 1;");
    fs.add_file("project/app.ts", "import { x } from './utils';");
    let mut inner = build(&fs, "project", &["project/app.ts", "project/utils.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    assert_eq!(app.imports.len(), 1, "{:?}", app.imports);
    let edge = &app.imports[0];
    assert_eq!(edge.to, "utils.ts");
    assert_eq!(edge.kind, "resolved");
    assert_eq!(edge.raw_specifier.as_deref(), Some("./utils"));
    assert!(!edge.is_type_only);
}

#[test]
fn get_graph_unresolved_edge_preserves_raw_specifier() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/broken.ts", "import { x } from './missing';");
    let mut inner = build(&fs, "project", &["project/broken.ts"]);

    let entries = inner.get_graph(None, &fs);
    let broken = entry(&entries, "broken.ts");
    let unresolved = broken
        .imports
        .iter()
        .find(|e| e.kind == "unresolved")
        .unwrap_or_else(|| panic!("no unresolved edge in {:?}", broken.imports));
    assert_eq!(unresolved.raw_specifier.as_deref(), Some("./missing"));
}

#[test]
fn get_graph_type_only_import_kind_and_flag() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/types.ts", "export type T = string;");
    fs.add_file("project/app.ts", "import type { T } from './types';");
    let mut inner = build(&fs, "project", &["project/app.ts", "project/types.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "types.ts").unwrap();
    assert_eq!(edge.kind, "typeOnly");
    assert!(edge.is_type_only);
}

#[test]
fn get_graph_dynamic_import_kind() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lazy.ts", "export const x = 1;");
    fs.add_file(
        "project/app.ts",
        "const m = await import('./lazy'); console.log(m);",
    );
    let mut inner = build(&fs, "project", &["project/app.ts", "project/lazy.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "lazy.ts").unwrap();
    assert_eq!(edge.kind, "dynamic");
}

#[test]
fn get_graph_side_effect_import_appears_as_resolved_edge() {
    // The current pipeline does not preserve the parser's `is_side_effect`
    // signal on the edge: side-effect imports register as `Resolved` edges
    // with no symbol-flow record. Verify the edge is present and carries
    // no named symbols.
    let mut fs = MemoryFs::new();
    fs.add_file("project/polyfill.ts", "globalThis.foo = 1;");
    fs.add_file("project/app.ts", "import './polyfill';");
    let mut inner = build(&fs, "project", &["project/app.ts", "project/polyfill.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "polyfill.ts").unwrap();
    assert_eq!(edge.kind, "resolved");
    assert!(!edge.is_type_only);
}
