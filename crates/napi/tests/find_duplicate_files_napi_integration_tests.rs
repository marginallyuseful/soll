//! End-to-end test: build a small workspace through `SollInner` (which
//! the napi-exported `Soll` wraps) and verify `find_duplicate_files`
//! reports the right groups and the right wire shape.

use soll_core::vfs::MemoryFs;
use soll_napi::conversions::JsDuplicateGroup;
use soll_napi::graph_api::{BuildGraphInput, SollInner};

#[test]
fn no_duplicates_returns_empty() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/app.ts", "export const x = 1;");
    fs.add_file("project/lib.ts", "export const y = 2;");

    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec!["project/app.ts".into(), "project/lib.ts".into()],
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, &fs);

    let groups = inner.find_duplicate_files();
    assert!(groups.is_empty(), "expected no duplicates, got {groups:?}");
}

#[test]
fn case_insensitive_collision_across_directories() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/src/Button.tsx", "export const Button = 1;");
    fs.add_file("project/lib/button.ts", "export const button = 1;");

    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec![
            "project/src/Button.tsx".into(),
            "project/lib/button.ts".into(),
        ],
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, &fs);

    let groups = inner.find_duplicate_files();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].stem, "button");
    assert_eq!(
        groups[0].paths,
        vec!["lib/button.ts".to_string(), "src/Button.tsx".to_string()]
    );
}

#[test]
fn json_wire_shape_uses_camel_case_safe_field_names() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/a/x.ts", "export const a = 1;");
    fs.add_file("project/b/x.ts", "export const b = 1;");

    let input = BuildGraphInput {
        root: "project".to_string(),
        files: vec!["project/a/x.ts".into(), "project/b/x.ts".into()],
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, &fs);

    // Convert through the wire type to lock the JSON shape that JS receives.
    // `inner.find_duplicate_files()` returns the engine type without serde
    // decoration; `JsDuplicateGroup` carries the camelCase wire shape.
    let groups: Vec<JsDuplicateGroup> = inner
        .find_duplicate_files()
        .into_iter()
        .map(JsDuplicateGroup::from)
        .collect();
    let json = serde_json::to_value(&groups).expect("serialise");

    // Locks field names. `JsDuplicateGroup` uses `stem` and `paths` —
    // both already single-word, so napi's snake_case→camelCase rename
    // is a no-op, but assert the shape so an accidental rename breaks
    // this test.
    assert_eq!(json[0]["stem"], "x");
    assert!(json[0]["paths"].is_array());
    assert_eq!(json[0]["paths"][0], "a/x.ts");
    assert_eq!(json[0]["paths"][1], "b/x.ts");
}
