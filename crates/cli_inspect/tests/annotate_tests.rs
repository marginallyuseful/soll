//! Tests for annotation extraction and display filtering.

use std::collections::HashMap;

use soll_cli_inspect::annotate::extract_annotations;
use soll_cli_inspect::output::DisplayFilter;
use soll_core::annotations::Annotations;

#[test]
fn extract_annotations_returns_hashmap_values() {
    let mut anns = Annotations::new();
    let mut m = HashMap::new();
    m.insert("hasStarExport".to_owned(), "true".to_owned());
    anns.set("barrel", &m);

    let map = extract_annotations(&anns, &DisplayFilter::All);
    assert!(map.contains_key("barrel"));
}

#[test]
fn extract_annotations_returns_string_values() {
    let mut anns = Annotations::new();
    anns.set("visible", &"hello".to_owned());

    let map = extract_annotations(&anns, &DisplayFilter::All);
    assert_eq!(map["visible"], serde_json::json!("hello"));
}

#[test]
fn extract_annotations_hide_filter_removes_specified_keys() {
    let mut anns = Annotations::new();
    anns.set("barrel", &true);
    anns.set("gha", &"build".to_owned());

    let filter = DisplayFilter::Hide(vec!["barrel".to_string()]);
    let map = extract_annotations(&anns, &filter);

    assert!(!map.contains_key("barrel"), "barrel must be hidden");
    assert!(map.contains_key("gha"), "gha must be visible");
}

#[test]
fn extract_annotations_show_filter_keeps_only_specified_keys() {
    let mut anns = Annotations::new();
    anns.set("barrel", &true);
    anns.set("gha", &"build".to_owned());
    anns.set("other", &"x".to_owned());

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
