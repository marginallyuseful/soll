use std::collections::HashMap;

use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};

const KEY: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("test.map", TypeTag::HashMapStringString);

fn map(count: usize) -> HashMap<String, String> {
    (0..count)
        .map(|i| (format!("key-{i:02}"), format!("value-{i:02}")))
        .collect()
}

#[test]
fn set_map_gives_equal_bytes_for_two_maps_with_equal_content() {
    let mut first = Annotations::new();
    let mut second = Annotations::new();

    first.set_map(&KEY, &map(32));
    second.set_map(&KEY, &map(32));

    assert!(first.raw_entries()[0].value == second.raw_entries()[0].value);
}

#[test]
fn set_map_bytes_decode_as_the_original_map() {
    let original = map(32);
    let mut annotations = Annotations::new();

    annotations.set_map(&KEY, &original);

    assert_eq!(annotations.get(&KEY), Some(original));
}

#[test]
fn set_map_replaces_an_existing_value_for_the_key() {
    let mut annotations = Annotations::new();
    annotations.set_map(&KEY, &map(3));

    annotations.set_map(&KEY, &map(5));

    assert_eq!(annotations.raw_entries().len(), 1);
    assert_eq!(annotations.get(&KEY).map(|m| m.len()), Some(5));
}
