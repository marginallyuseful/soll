use soll_core::jsonc::{is_jsonc_file_name, strip_jsonc};

fn parse(source: &str) -> serde_json::Value {
    serde_json::from_str(&strip_jsonc(source)).unwrap()
}

#[test]
fn line_comment_is_removed() {
    assert_eq!(parse("{\n// c\n\"a\": 1}"), serde_json::json!({"a": 1}));
}

#[test]
fn block_comment_is_removed_across_lines() {
    assert_eq!(parse("{/* a\n b */\"a\": 1}"), serde_json::json!({"a": 1}));
}

#[test]
fn trailing_commas_are_removed_in_objects_and_arrays() {
    assert_eq!(
        parse("{\"a\": [1, 2, ], \"b\": {\"c\": 1,\n},\n}"),
        serde_json::json!({"a": [1, 2], "b": {"c": 1}})
    );
}

#[test]
fn comment_markers_inside_strings_are_kept() {
    assert_eq!(
        parse(r#"{"a": "x//y", "b": "/* z */", "c": "q\"//r", "d": "e,]"}"#),
        serde_json::json!({"a": "x//y", "b": "/* z */", "c": "q\"//r", "d": "e,]"})
    );
}

#[test]
fn comma_before_comment_before_closing_bracket_is_removed() {
    assert_eq!(parse("[1, // c\n]"), serde_json::json!([1]));
}

#[test]
fn comma_between_values_is_kept() {
    assert_eq!(parse("[1, /* c */ 2]"), serde_json::json!([1, 2]));
}

#[test]
fn line_and_column_positions_are_preserved() {
    let source = "{ /* a */ \"a\": 1,\n  // c\n  \"b\": 2 }";
    assert_eq!(strip_jsonc(source).len(), source.len());
    assert_eq!(strip_jsonc(source).lines().count(), source.lines().count());
}

#[test]
fn plain_json_is_unchanged() {
    assert_eq!(strip_jsonc("{\"a\": 1}"), "{\"a\": 1}");
}

#[test]
fn unicode_content_survives() {
    assert_eq!(
        parse("{\"é\": \"日本\"} // ü"),
        serde_json::json!({"é": "日本"})
    );
}

#[test]
fn jsonc_file_names_are_recognised() {
    for name in [
        "tsconfig.json",
        "tsconfig.build.json",
        "jsconfig.json",
        "jsconfig.app.json",
    ] {
        assert!(is_jsonc_file_name(name), "{name}");
    }
    for name in [
        "package.json",
        "tsconfig.jsonc",
        "tsconfig.",
        "mytsconfig.json",
        "tsconfigx.json",
    ] {
        assert!(!is_jsonc_file_name(name), "{name}");
    }
}
