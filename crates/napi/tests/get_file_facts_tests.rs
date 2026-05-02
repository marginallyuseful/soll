//! Tests for SollInner::get_file_facts.

use soll_core::vfs::MemoryFs;
use soll_napi::conversions::{
    JsExportRecord, JsFileFactsEntry, JsGetFileFactsOptions, JsResolvedImport,
};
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
    let opts = JsGetFileFactsOptions {
        use_cache: Some(false),
    };
    assert_eq!(opts.use_cache, Some(false));

    let entry = JsFileFactsEntry {
        status: "not_found".to_string(),
        path: "src/foo.ts".to_string(),
        imports: vec![],
        exports: vec![],
        annotations: vec![],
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

    let result = inner.get_file_facts(&["project/missing.ts".to_string()], false, &fs);

    assert_eq!(result.len(), 1);
    assert_eq!(result[0].status, "not_found");
    assert_eq!(result[0].path, "project/missing.ts");
    assert!(result[0].imports.is_empty());
}

#[test]
fn get_file_facts_resolves_imports_for_untracked_file() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/utils.ts", "export function greet() {}");
    let mut inner = build(&fs, "project", &["project/utils.ts"]);

    // Add an untracked file that imports utils
    fs.add_file("project/index.ts", "import { greet } from './utils';");

    let result = inner.get_file_facts(&["project/index.ts".to_string()], false, &fs);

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

    let result = inner.get_file_facts(&["project/index.ts".to_string()], false, &fs);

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

    let result = inner.get_file_facts(
        &[
            "project/a.ts".to_string(),
            "project/missing.ts".to_string(),
        ],
        false,
        &fs,
    );

    assert_eq!(result.len(), 2);
    assert_eq!(result[0].status, "ok");
    assert_eq!(result[1].status, "not_found");
}

#[test]
fn get_file_facts_use_cache_false_produces_same_result_as_default() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/index.ts", "import { foo } from './utils';");
    fs.add_file("project/utils.ts", "export function foo() {}");
    let mut inner = build(
        &fs,
        "project",
        &["project/index.ts", "project/utils.ts"],
    );

    let without_cache = inner.get_file_facts(&["project/index.ts".to_string()], false, &fs);
    let with_cache_opt = inner.get_file_facts(&["project/index.ts".to_string()], true, &fs);

    // Both paths should return the same logical result
    assert_eq!(without_cache[0].status, with_cache_opt[0].status);
    assert_eq!(without_cache[0].imports.len(), with_cache_opt[0].imports.len());
    assert_eq!(
        without_cache[0].imports[0].specifier,
        with_cache_opt[0].imports[0].specifier
    );
}

#[test]
fn get_file_facts_type_only_import_sets_kind_and_flag() {
    let mut fs = MemoryFs::new();
    fs.add_file(
        "project/index.ts",
        "import type { Foo } from './types';",
    );
    fs.add_file("project/types.ts", "export type Foo = string;");
    let mut inner = build(&fs, "project", &["project/types.ts"]);

    let result = inner.get_file_facts(&["project/index.ts".to_string()], false, &fs);

    assert_eq!(result[0].status, "ok");
    assert_eq!(result[0].imports[0].kind, "type_only");
    assert!(result[0].imports[0].is_type_only);
}
