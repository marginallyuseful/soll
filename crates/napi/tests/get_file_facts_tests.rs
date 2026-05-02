//! Tests for SollInner::get_file_facts.

use soll_core::vfs::MemoryFs;
use soll_napi::conversions::{JsExportRecord, JsFileFactsEntry, JsResolvedImport};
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
fn types_compile_and_default() {
    let entry = JsFileFactsEntry {
        status: "not_found".to_string(),
        path: "src/foo.ts".to_string(),
        imports: vec![],
        exports: vec![],
        annotations: vec![],
        diagnostics: vec![],
    };
    assert_eq!(entry.status, "not_found");

    let imp = JsResolvedImport {
        specifier: "./utils".to_string(),
        resolved_path: Some("utils.ts".to_string()),
        external_package: None,
        kind: "resolved".to_string(),
        is_type_only: false,
    };
    assert_eq!(imp.kind, "resolved");

    let exp = JsExportRecord {
        kind: "named".to_string(),
        names: vec!["foo".to_string()],
        source: None,
        is_type_only: false,
    };
    assert_eq!(exp.kind, "named");
}

#[test]
fn get_file_facts_not_found_for_missing_file() {
    let fs = MemoryFs::new();
    let mut inner = build(&fs, "project", &[]);

    // Paths use the same convention as get_affected_files: absolute or root-relative.
    let result = inner.get_file_facts(&["missing.ts".to_string()], &fs);

    assert_eq!(result.len(), 1);
    assert_eq!(result[0].status, "not_found");
    assert_eq!(result[0].path, "missing.ts");
    assert!(result[0].imports.is_empty());
}

#[test]
fn get_file_facts_resolves_imports_for_untracked_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.ts", "export function greet() {}");
    let mut inner = build(&fs, "project", &["project/utils.ts"]);

    // Add an untracked file that imports utils
    fs.add_file("project/index.ts", "import { greet } from './utils';");

    let result = inner.get_file_facts(&["index.ts".to_string()], &fs);

    assert_eq!(result.len(), 1);
    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].imports.len(), 1);
    assert_eq!(result[0].imports[0].specifier, "./utils");
    assert_eq!(
        result[0].imports[0].resolved_path,
        Some("utils.ts".to_string())
    );
    assert_eq!(result[0].imports[0].kind, "resolved");
    assert!(!result[0].imports[0].is_type_only);
}

#[test]
fn get_file_facts_marks_external_package_imports() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import { useState } from 'react';");
    let mut inner = build(&fs, "project", &["project/index.ts"]);

    let result = inner.get_file_facts(&["index.ts".to_string()], &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].imports[0].specifier, "react");
    assert_eq!(result[0].imports[0].kind, "external");
    assert_eq!(
        result[0].imports[0].external_package,
        Some("react".to_string())
    );
    assert!(result[0].imports[0].resolved_path.is_none());
}

#[test]
fn get_file_facts_mixed_batch_ok_and_not_found() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    let result = inner.get_file_facts(&["a.ts".to_string(), "missing.ts".to_string()], &fs);

    assert_eq!(result.len(), 2);
    assert_eq!(result[0].status, "ok");
    assert_eq!(result[1].status, "not_found");
}

#[test]
fn get_file_facts_type_only_import_sets_kind_and_flag() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import type { Foo } from './types';");
    fs.add_file("project/types.ts", "export type Foo = string;");
    let mut inner = build(&fs, "project", &["project/types.ts"]);

    let result = inner.get_file_facts(&["index.ts".to_string()], &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].imports[0].kind, "type_only");
    assert!(result[0].imports[0].is_type_only);
}

#[test]
fn get_file_facts_dynamic_import_sets_kind() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "const m = import('./lazy');");
    fs.add_file("project/lazy.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/lazy.ts"]);

    let result = inner.get_file_facts(&["index.ts".to_string()], &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].imports.len(), 1);
    assert_eq!(result[0].imports[0].specifier, "./lazy");
    assert_eq!(result[0].imports[0].kind, "dynamic");
    assert!(!result[0].imports[0].is_type_only);
}

#[test]
fn get_file_facts_side_effect_import_sets_kind() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import './polyfill';");
    fs.add_file("project/polyfill.ts", "globalThis.__x = 1;");
    let mut inner = build(&fs, "project", &["project/polyfill.ts"]);

    let result = inner.get_file_facts(&["index.ts".to_string()], &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].imports[0].specifier, "./polyfill");
    assert_eq!(result[0].imports[0].kind, "side_effect");
}

#[test]
fn get_file_facts_re_export_named_exports_carry_source() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export { foo } from './foo';");
    fs.add_file("project/foo.ts", "export const foo = 1;");
    let mut inner = build(&fs, "project", &["project/foo.ts"]);

    let result = inner.get_file_facts(&["index.ts".to_string()], &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].exports.len(), 1);
    assert_eq!(result[0].exports[0].kind, "re_export_named");
    assert_eq!(result[0].exports[0].source, Some("./foo".to_string()));
    assert_eq!(result[0].exports[0].names, vec!["foo".to_string()]);
}

#[test]
fn get_file_facts_re_export_wildcard_carries_source() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export * from './foo';");
    fs.add_file("project/foo.ts", "export const foo = 1;");
    let mut inner = build(&fs, "project", &["project/foo.ts"]);

    let result = inner.get_file_facts(&["index.ts".to_string()], &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].exports[0].kind, "re_export_wildcard");
    assert_eq!(result[0].exports[0].source, Some("./foo".to_string()));
}

#[test]
fn get_file_facts_path_field_is_root_relative_for_both_ok_and_not_found() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/a.ts"]);

    // Same input shape (root-relative) for both an existing and missing file —
    // the `path` field should mirror the input verbatim (no normalisation
    // pretence) and is consistent between the two arms.
    let result = inner.get_file_facts(&["a.ts".to_string(), "missing.ts".to_string()], &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].path, "a.ts");
    assert_eq!(result[1].status, "not_found");
    assert_eq!(result[1].path, "missing.ts");
}

#[test]
fn get_file_facts_diagnostics_field_is_present_and_empty_on_clean_parse() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "export const x = 1;");
    let mut inner = build(&fs, "project", &["project/index.ts"]);

    let result = inner.get_file_facts(&["index.ts".to_string()], &fs);

    assert_eq!(result[0].status, "ok");
    // Field exists and is empty for a syntactically clean file.
    assert!(result[0].diagnostics.is_empty());
}
