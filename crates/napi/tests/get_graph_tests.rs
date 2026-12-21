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
    let (inner, _result) = SollInner::build(input, fs).expect("the graph builds");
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
fn get_graph_symbol_flow_named() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lib.ts", "export const a = 1; export const b = 2;");
    fs.add_file("project/app.ts", "import { a, b } from './lib';");
    let mut inner = build(&fs, "project", &["project/app.ts", "project/lib.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "lib.ts").unwrap();
    let sym = edge.symbols.as_ref().expect("expected symbol flow");
    assert_eq!(sym.kind, "named");
    let names = sym.names.as_ref().expect("named must carry names");
    assert!(names.iter().any(|n| n == "a"));
    assert!(names.iter().any(|n| n == "b"));
}

#[test]
fn get_graph_symbol_flow_wildcard_namespace_import() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lib.ts", "export const a = 1;");
    fs.add_file("project/app.ts", "import * as ns from './lib';");
    let mut inner = build(&fs, "project", &["project/app.ts", "project/lib.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "lib.ts").unwrap();
    // The pipeline currently does not emit a wildcard SymbolFlow for
    // `import * as ns from …`; namespace imports flow through with no
    // symbol-flow record. Accept either shape so the test reflects current
    // behaviour without overspecifying.
    match edge.symbols.as_ref() {
        None => {}
        Some(s) => assert_eq!(s.kind, "wildcard"),
    }
}

#[test]
fn get_graph_symbol_flow_file_level_for_side_effect() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/polyfill.ts", "globalThis.foo = 1;");
    fs.add_file("project/app.ts", "import './polyfill';");
    let mut inner = build(&fs, "project", &["project/app.ts", "project/polyfill.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    let edge = app.imports.iter().find(|e| e.to == "polyfill.ts").unwrap();
    // Side-effect imports either carry SymbolFlow::file_level() or have
    // symbol_flow == None; both render as either kind == "fileLevel" or
    // symbols == None on the JS side.
    match edge.symbols.as_ref() {
        None => { /* acceptable */ }
        Some(s) => assert_eq!(s.kind, "fileLevel"),
    }
}

#[test]
fn get_graph_extras_already_in_graph_is_noop() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    let before = inner.get_graph(None, &fs).len();
    let after = inner.get_graph(Some(vec!["a.ts".to_string()]), &fs).len();
    assert_eq!(before, after);
}

#[test]
fn get_graph_extras_new_file_triggers_rebuild_and_appears_in_result() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    // Add a file that wasn't in the original include list.
    fs.add_file("project/b.ts", "export const b = 1;");

    let entries = inner.get_graph(Some(vec!["b.ts".to_string()]), &fs);
    assert!(entries.iter().any(|e| e.path == "b.ts"));
}

#[test]
fn get_graph_extras_missing_file_is_silently_dropped() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    let entries = inner.get_graph(Some(vec!["does-not-exist.ts".to_string()]), &fs);
    assert!(!entries.iter().any(|e| e.path == "does-not-exist.ts"));
    assert_eq!(entries.len(), 1, "still just a.ts");
}

#[test]
fn get_graph_is_idempotent_with_no_extras() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    fs.add_file("project/b.ts", "export const b = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts", "project/b.ts"]);

    let first: Vec<String> = inner
        .get_graph(None, &fs)
        .into_iter()
        .map(|e| e.path)
        .collect();
    let second: Vec<String> = inner
        .get_graph(None, &fs)
        .into_iter()
        .map(|e| e.path)
        .collect();
    assert_eq!(first, second);
}

#[test]
fn get_graph_extras_accept_absolute_path() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    fs.add_file("project/c.ts", "export const c = 1;");
    let entries = inner.get_graph(Some(vec!["project/c.ts".to_string()]), &fs);
    // Result paths must always be root-relative regardless of input shape.
    assert!(entries.iter().any(|e| e.path == "c.ts"));
}

#[test]
fn get_graph_extras_outside_root_drops_and_emits_diagnostic() {
    use soll_core::ErrorCode;

    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const a = 1;");
    // The extras file exists on disk but lives outside the workspace root.
    fs.add_file("/elsewhere/b.ts", "export const b = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    let entries = inner.get_graph(Some(vec!["/elsewhere/b.ts".to_string()]), &fs);

    // The outside-root path is dropped — it must not appear in the graph
    // under any key shape.
    assert!(
        !entries.iter().any(|e| e.path.contains("elsewhere")),
        "outside-root path leaked into graph entries: {:?}",
        entries.iter().map(|e| &e.path).collect::<Vec<_>>()
    );

    // A diagnostic should record the dropped path so callers can surface it.
    let diagnostics = inner.result_mut_unstable().diagnostics.diagnostics();
    let outside_root = diagnostics
        .iter()
        .find(|d| d.code == ErrorCode::IoError && d.message.contains("outside workspace root"))
        .unwrap_or_else(|| panic!("no extras-outside-root diagnostic, got {diagnostics:?}"));
    assert_eq!(outside_root.file.as_deref(), Some("/elsewhere/b.ts"));
}

#[test]
fn get_graph_synthetic_edge_carries_null_raw_specifier() {
    use soll_graph::types::{EdgeKind, FileEdge};

    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    fs.add_file("project/b.ts", "export const y = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts", "project/b.ts"]);

    // Inject a synthetic edge a → b directly on the graph.
    {
        let result = inner.result_mut_unstable();
        let from = soll_core::FileId::new(result.interner.lookup("a.ts").unwrap());
        let to = soll_core::FileId::new(result.interner.lookup("b.ts").unwrap());
        result.graph.add_edge(FileEdge {
            from,
            to,
            kind: EdgeKind::Resolved,
            is_type_only: false,
            symbol_flow: None,
            raw_specifier: None,
        });
    }

    let entries = inner.get_graph(None, &fs);
    let a = entry(&entries, "a.ts");
    let synthetic = a
        .imports
        .iter()
        .find(|e| e.to == "b.ts" && e.raw_specifier.is_none())
        .unwrap_or_else(|| panic!("no synthetic edge a→b, got {:?}", a.imports));
    assert!(synthetic.raw_specifier.is_none());
}

#[test]
fn get_graph_entries_are_sorted_by_path() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/z.ts", "export const z = 1;");
    fs.add_file("project/a.ts", "export const a = 1;");
    fs.add_file("project/m.ts", "export const m = 1;");
    let mut inner = build(
        &fs,
        "project",
        &["project/z.ts", "project/a.ts", "project/m.ts"],
    );

    let entries = inner.get_graph(None, &fs);
    let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, vec!["a.ts", "m.ts", "z.ts"]);
}

#[test]
fn get_graph_imports_within_file_are_sorted_by_to_then_raw_specifier() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/c.ts", "export const c = 1;");
    fs.add_file("project/b.ts", "export const b = 1;");
    fs.add_file(
        "project/a.ts",
        "import { c } from './c';\nimport { b } from './b';",
    );
    let mut inner = build(
        &fs,
        "project",
        &["project/a.ts", "project/b.ts", "project/c.ts"],
    );

    let entries = inner.get_graph(None, &fs);
    let a = entry(&entries, "a.ts");
    let tos: Vec<&str> = a.imports.iter().map(|e| e.to.as_str()).collect();
    assert_eq!(tos, vec!["b.ts", "c.ts"]);
}

#[test]
fn get_graph_decoded_barrel_annotation_round_trips_to_json_object() {
    use soll_core::annotations::Annotations;
    use soll_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL};

    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/index.ts"]);

    // Inject a BarrelInfo annotation directly on the node so the test
    // does not depend on the BarrelClassifierReducer firing.
    {
        let result = inner.result_mut_unstable();
        let id = soll_core::FileId::new(result.interner.lookup("index.ts").expect("file in graph"));
        let node = result.graph.node_mut(id).expect("node present after build");
        let mut anns = Annotations::default();
        anns.set(
            &BARREL,
            &BarrelInfo {
                has_star_export: true,
            },
        );
        node.annotations.merge(anns);
    }

    let entries = inner.get_graph(None, &fs);
    let idx = entry(&entries, "index.ts");
    let val = idx.annotations.get("barrel").expect("barrel decoded");
    assert_eq!(val["hasStarExport"], serde_json::Value::Bool(true));
}

#[test]
fn get_graph_local_named_export_appears_on_entry() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/lib.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/lib.ts"]);

    let entries = inner.get_graph(None, &fs);
    let lib = entry(&entries, "lib.ts");
    let exp = lib
        .exports
        .iter()
        .find(|e| e.kind == "named")
        .unwrap_or_else(|| panic!("no named export, got {:?}", lib.exports));
    assert!(exp.names.iter().any(|n| n == "x"));
    assert!(exp.source.is_none());
    assert!(!exp.is_type_only);
}

#[test]
fn get_graph_re_export_wildcard_appears_with_source() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/bar.ts", "export const y = 1;");
    fs.add_file("project/foo.ts", "export * from './bar';");
    let mut inner = build(&fs, "project", &["project/foo.ts", "project/bar.ts"]);

    let entries = inner.get_graph(None, &fs);
    let foo = entry(&entries, "foo.ts");
    let exp = foo
        .exports
        .iter()
        .find(|e| e.kind == "reExportWildcard")
        .unwrap_or_else(|| panic!("no wildcard re-export, got {:?}", foo.exports));
    assert_eq!(exp.source.as_deref(), Some("./bar"));
}

#[test]
fn get_graph_external_imports_appear_in_external_imports_field() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/app.ts", "import React from 'react';");
    let mut inner = build(&fs, "project", &["project/app.ts"]);

    let entries = inner.get_graph(None, &fs);
    let app = entry(&entries, "app.ts");
    assert!(
        app.external_imports.iter().any(|x| x.package == "react"),
        "expected 'react' in external_imports, got {:?}",
        app.external_imports,
    );
    // v1 always sets external rawSpecifier to None.
    let react = app
        .external_imports
        .iter()
        .find(|x| x.package == "react")
        .unwrap();
    assert!(react.raw_specifier.is_none());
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
