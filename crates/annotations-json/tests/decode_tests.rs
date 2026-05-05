//! Round-trip tests for `decode_annotations`. Each test attaches a typed
//! annotation and verifies the JSON shape matches the input.

use soll_annotations_json::decode_annotations;
use soll_core::annotations::{Annotation, Annotations, TypeTag};
use soll_core::gha::GHA_AFFECTED_JOBS;
use soll_graph::reducer::builtins::barrel_classifier::{BarrelInfo, BARREL};

#[test]
fn decode_barrel_info_round_trips_to_json_object() {
    let mut anns = Annotations::default();
    anns.set(
        &BARREL,
        &BarrelInfo {
            has_star_export: true,
        },
    );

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

#[test]
fn decode_string_annotation_round_trips() {
    let payload = postcard::to_allocvec(&"hello".to_string()).expect("serialise string");
    let mut bytes = Vec::with_capacity(1 + payload.len());
    bytes.push(TypeTag::String as u8);
    bytes.extend_from_slice(&payload);
    let anns = Annotations::from_raw(vec![Annotation {
        key: "greeting".to_string(),
        value: bytes,
    }]);

    let map = decode_annotations(&anns);
    assert_eq!(map.get("greeting"), Some(&serde_json::json!("hello")));
}

#[test]
fn decode_gha_affected_jobs_round_trips() {
    let mut anns = Annotations::default();
    anns.set(
        &GHA_AFFECTED_JOBS,
        &vec!["build".to_string(), "test".to_string()],
    );

    let map = decode_annotations(&anns);
    assert_eq!(
        map.get(GHA_AFFECTED_JOBS.name),
        Some(&serde_json::json!(["build", "test"])),
    );
}

#[test]
fn decode_unknown_tag_byte_is_silently_skipped() {
    // 0xff is unused by TypeTag.
    let anns = Annotations::from_raw(vec![Annotation {
        key: "mystery".to_string(),
        value: vec![0xff, 0x00, 0x01],
    }]);

    let map = decode_annotations(&anns);
    assert!(map.is_empty(), "unknown tag must be skipped, not crash");
}
