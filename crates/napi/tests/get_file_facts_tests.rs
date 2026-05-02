//! Tests for SollInner::get_file_facts.

use soll_napi::conversions::{
    JsExportRecord, JsFileFactsEntry, JsGetFileFactsOptions, JsResolvedImport,
};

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
