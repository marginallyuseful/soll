use std::collections::HashMap;

use soll_core::annotations::{Annotation, AnnotationKey, Annotations, TypeTag};

const STRINGS: AnnotationKey<Vec<String>> = AnnotationKey::new("strings", TypeTag::VecString);
const FLAG: AnnotationKey<bool> = AnnotationKey::new("flag", TypeTag::Bool);
const TEXT: AnnotationKey<String> = AnnotationKey::new("text", TypeTag::String);
const MAP: AnnotationKey<HashMap<String, String>> =
    AnnotationKey::new("map", TypeTag::HashMapStringString);

fn only_entry(annotations: &Annotations) -> &Annotation {
    &annotations.raw_entries()[0]
}

fn strings_entry(value: Vec<String>) -> Annotations {
    let mut annotations = Annotations::new();
    annotations.set(&STRINGS, &value);
    annotations
}

#[test]
fn an_empty_list_is_an_empty_annotation() {
    let annotations = strings_entry(Vec::new());

    assert_eq!(annotations.get(&STRINGS), Some(Vec::new()));
    assert!(only_entry(&annotations).is_empty());
}

#[test]
fn a_list_with_one_item_is_not_an_empty_annotation() {
    let annotations = strings_entry(vec!["a".to_owned()]);

    assert_eq!(annotations.get(&STRINGS), Some(vec!["a".to_owned()]));
    assert!(!only_entry(&annotations).is_empty());
}

#[test]
fn a_list_with_one_empty_string_is_not_an_empty_annotation() {
    let annotations = strings_entry(vec![String::new()]);

    assert_eq!(annotations.get(&STRINGS), Some(vec![String::new()]));
    assert!(!only_entry(&annotations).is_empty());
}

#[test]
fn false_is_an_empty_annotation_and_true_is_not() {
    let mut off = Annotations::new();
    off.set(&FLAG, &false);
    let mut on = Annotations::new();
    on.set(&FLAG, &true);

    assert!(only_entry(&off).is_empty());
    assert!(!only_entry(&on).is_empty());
}

#[test]
fn an_empty_string_is_an_empty_annotation_and_text_is_not() {
    let mut blank = Annotations::new();
    blank.set(&TEXT, &String::new());
    let mut text = Annotations::new();
    text.set(&TEXT, &"a".to_owned());

    assert!(only_entry(&blank).is_empty());
    assert!(!only_entry(&text).is_empty());
}

#[test]
fn an_empty_map_is_an_empty_annotation_and_a_map_with_one_entry_is_not() {
    let mut none = Annotations::new();
    none.set_map(&MAP, &HashMap::new());
    let mut one = Annotations::new();
    one.set_map(&MAP, &HashMap::from([("k".to_owned(), "v".to_owned())]));

    assert!(only_entry(&none).is_empty());
    assert!(!only_entry(&one).is_empty());
}

#[test]
fn a_value_with_only_the_tag_byte_is_an_empty_annotation() {
    let annotation = Annotation {
        key: "tag-only".to_owned(),
        value: vec![TypeTag::VecString as u8],
    };

    assert!(annotation.is_empty());
}

#[test]
fn the_emptiness_check_agrees_with_the_decoded_value_for_every_encoded_list_length() {
    for length in 0..300usize {
        let value = vec![String::new(); length];
        let annotations = strings_entry(value.clone());

        let decoded = annotations.get(&STRINGS).expect("the list decodes");

        assert_eq!(decoded, value);
        assert_eq!(only_entry(&annotations).is_empty(), decoded.is_empty());
    }
}
