use std::collections::HashMap;

use serde::Serialize;
use serde_json::{json, Map, Value};
use soll_core::json::{
    entries_in_specified_file_order, sorted_entries, to_sorted_value, to_string, to_string_pretty,
};

#[derive(Serialize)]
struct Envelope {
    zebra: u32,
    alpha: HashMap<String, Value>,
    middle: Value,
}

fn map_with_keys_in_order(keys: &[&str]) -> Map<String, Value> {
    keys.iter()
        .map(|key| (key.to_string(), json!({ "z": 1, "a": 2 })))
        .collect()
}

fn envelope_with_keys_in_order(keys: &[&str]) -> Envelope {
    Envelope {
        zebra: 1,
        alpha: map_with_keys_in_order(keys).into_iter().collect(),
        middle: Value::Object(map_with_keys_in_order(keys)),
    }
}

#[test]
fn to_string_sorts_struct_fields_and_nested_objects() {
    let json = to_string(&envelope_with_keys_in_order(&["b", "a"])).unwrap();

    assert_eq!(
        json,
        r#"{"alpha":{"a":{"a":2,"z":1},"b":{"a":2,"z":1}},"middle":{"a":{"a":2,"z":1},"b":{"a":2,"z":1}},"zebra":1}"#
    );
}

#[test]
fn to_string_prints_the_same_bytes_for_two_insertion_orders() {
    let forward = to_string(&envelope_with_keys_in_order(&["a", "b", "c"])).unwrap();
    let backward = to_string(&envelope_with_keys_in_order(&["c", "b", "a"])).unwrap();

    assert_eq!(forward, backward);
}

#[test]
fn to_string_pretty_sorts_struct_fields_and_nested_objects() {
    let json = to_string_pretty(&envelope_with_keys_in_order(&["b", "a"])).unwrap();

    let top_level_keys: Vec<&str> = json
        .lines()
        .filter(|line| line.starts_with("  \""))
        .map(|line| line.trim().split('"').nth(1).unwrap())
        .collect();
    assert_eq!(top_level_keys, ["alpha", "middle", "zebra"]);
    assert!(json.find("\"a\": 2").unwrap() < json.find("\"z\": 1").unwrap());
}

#[test]
fn to_sorted_value_sorts_objects_inside_arrays() {
    let value = to_sorted_value(&json!([{ "z": 1, "a": 2 }])).unwrap();

    #[allow(clippy::disallowed_methods)]
    let printed = serde_json::to_string(&value).unwrap();
    assert_eq!(printed, r#"[{"a":2,"z":1}]"#);
}

#[test]
fn sorted_entries_returns_keys_in_sorted_order() {
    let map = map_with_keys_in_order(&["c", "a", "b"]);

    let keys: Vec<&str> = sorted_entries(&map)
        .into_iter()
        .map(|(key, _)| key.as_str())
        .collect();

    assert_eq!(keys, ["a", "b", "c"]);
}

#[test]
fn entries_in_specified_file_order_keeps_insertion_order() {
    let map = map_with_keys_in_order(&["c", "a", "b"]);

    let keys: Vec<&str> = entries_in_specified_file_order(&map)
        .map(|(key, _)| key.as_str())
        .collect();

    assert_eq!(keys, ["c", "a", "b"]);
}
