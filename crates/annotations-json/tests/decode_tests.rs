//! Round-trip tests for `decode_annotations`. Each test attaches a typed
//! annotation and verifies the JSON shape matches the input.

use soll_annotations_json::decode_annotations;
use soll_core::annotations::Annotations;
use soll_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL};

#[test]
fn decode_barrel_info_round_trips_to_json_object() {
    let mut anns = Annotations::default();
    anns.set(&BARREL, &BarrelInfo { has_star_export: true });

    let map = decode_annotations(&anns);
    let value = map.get("barrel").expect("barrel key present");
    assert_eq!(value["has_star_export"], serde_json::Value::Bool(true));
}

#[test]
fn decode_empty_annotations_returns_empty_map() {
    let anns = Annotations::default();
    let map = decode_annotations(&anns);
    assert!(map.is_empty());
}
