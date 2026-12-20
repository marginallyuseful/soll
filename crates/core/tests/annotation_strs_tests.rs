use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};

const STRINGS: AnnotationKey<Vec<String>> = AnnotationKey::new("strings", TypeTag::VecString);
const FLAG: AnnotationKey<bool> = AnnotationKey::new("strings", TypeTag::Bool);

#[test]
fn get_strs_returns_each_string_of_the_stored_vector() {
    let mut bag = Annotations::new();
    let stored = vec![
        "../fixtures/a.json".to_string(),
        String::new(),
        "ünï/cödé".to_string(),
    ];
    bag.set(&STRINGS, &stored);
    assert_eq!(bag.get_strs(&STRINGS).expect("strings"), stored);
    assert_eq!(bag.get(&STRINGS), Some(stored));
}

#[test]
fn get_strs_of_an_absent_key_is_none() {
    assert_eq!(Annotations::new().get_strs(&STRINGS), None);
}

#[test]
fn get_strs_of_another_type_tag_is_none() {
    let mut bag = Annotations::new();
    bag.set(&FLAG, &true);
    assert_eq!(bag.get_strs(&STRINGS), None);
}
