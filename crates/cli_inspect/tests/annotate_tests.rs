//! Tests for annotation extraction and display filtering.

use soll_cli_inspect::annotate::extract_annotations;
use soll_cli_inspect::output::DisplayFilter;
use soll_core::annotations::Annotations;

#[test]
fn extract_annotations_returns_json_stored_values() {
    let mut anns = Annotations::new();
    anns.set_json("barrel", &serde_json::json!({"hasStarExport": true}));

    let map = extract_annotations(&anns, &DisplayFilter::All);
    assert_eq!(map["barrel"], serde_json::json!({"hasStarExport": true}));
}

#[test]
fn extract_annotations_skips_non_json_postcard_values() {
    let mut anns = Annotations::new();
    anns.set_json("visible", &serde_json::json!("hello"));

    let map = extract_annotations(&anns, &DisplayFilter::All);
    assert!(map.contains_key("visible"));
}

#[test]
fn extract_annotations_hide_filter_removes_specified_keys() {
    let mut anns = Annotations::new();
    anns.set_json("barrel", &serde_json::json!(true));
    anns.set_json("gha", &serde_json::json!({"job": "build"}));

    let filter = DisplayFilter::Hide(vec!["barrel".to_string()]);
    let map = extract_annotations(&anns, &filter);

    assert!(!map.contains_key("barrel"), "barrel must be hidden");
    assert!(map.contains_key("gha"), "gha must be visible");
}

#[test]
fn extract_annotations_show_filter_keeps_only_specified_keys() {
    let mut anns = Annotations::new();
    anns.set_json("barrel", &serde_json::json!(true));
    anns.set_json("gha", &serde_json::json!({"job": "build"}));
    anns.set_json("other", &serde_json::json!("x"));

    let filter = DisplayFilter::Show(vec!["barrel".to_string(), "gha".to_string()]);
    let map = extract_annotations(&anns, &filter);

    assert!(map.contains_key("barrel"));
    assert!(map.contains_key("gha"));
    assert!(
        !map.contains_key("other"),
        "other must be hidden by show filter"
    );
}

#[test]
fn extract_annotations_empty_bag_returns_empty_map() {
    let anns = Annotations::new();
    let map = extract_annotations(&anns, &DisplayFilter::All);
    assert!(map.is_empty());
}
