//! Tests for TypeTag, AnnotationKey, and typed Annotations methods.

mod annotation_typetag {
    use std::collections::HashMap;

    use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};

    #[test]
    fn typetag_from_u8_round_trips_all_variants() {
        let variants = [
            (0, TypeTag::Bool),
            (1, TypeTag::U32),
            (2, TypeTag::String),
            (3, TypeTag::VecString),
            (4, TypeTag::HashMapStringString),
            (5, TypeTag::HashMapStringVecString),
            (6, TypeTag::HashMapStringVecU8),
            (7, TypeTag::GhaJobInfo),
            (8, TypeTag::VecGhaJobInfo),
            (9, TypeTag::SymbolFlow),
            (10, TypeTag::BarrelInfo),
            (11, TypeTag::VecPhpDeclaration),
            (12, TypeTag::ExternalDependency),
            (13, TypeTag::GeneratedHeader),
            (14, TypeTag::Generated),
            (15, TypeTag::JestConfig),
            (16, TypeTag::VitestConfig),
            (17, TypeTag::VitestWorkspace),
            (18, TypeTag::VitestAliases),
            (19, TypeTag::BunConfig),
            (20, TypeTag::VecSpringRoute),
            (21, TypeTag::VecKotlinDeclaration),
            (22, TypeTag::ContentHash8),
            (23, TypeTag::VecNonLiteralSpecifier),
            (24, TypeTag::IncompleteParse),
            (26, TypeTag::VecPythonStringTarget),
            (27, TypeTag::VecPythonPathRef),
            (28, TypeTag::VecPythonSite),
            (29, TypeTag::VecPythonTestLiteral),
            (30, TypeTag::VecPythonModuleMark),
            (31, TypeTag::PythonDirectoryDependencies),
            (32, TypeTag::ReadInputDirectoryDependencies),
        ];
        for (byte, expected) in variants {
            let tag = TypeTag::from_u8(byte);
            assert_eq!(
                tag,
                Some(expected),
                "from_u8({byte}) should be {expected:?}"
            );
            assert_eq!(expected as u8, byte, "{expected:?} as u8 should be {byte}");
        }
    }

    #[test]
    fn typetag_from_u8_returns_none_for_invalid_byte() {
        assert_eq!(TypeTag::from_u8(255), None);
        assert_eq!(TypeTag::from_u8(25), None);
        assert_eq!(TypeTag::from_u8(33), None);
        assert_eq!(TypeTag::from_u8(100), None);
    }

    #[test]
    fn typetag_from_u8_returns_none_for_bytes_reserved_by_other_branches() {
        assert_eq!(TypeTag::from_u8(25), None, "byte 25 is reserved");
    }

    #[test]
    fn set_typed_get_typed_round_trip_string() {
        let key: AnnotationKey<String> = AnnotationKey::new("test_string", TypeTag::String);
        let mut bag = Annotations::new();
        let value = "hello world".to_owned();
        bag.set(&key, &value);
        let retrieved = bag.get(&key);
        assert_eq!(retrieved, Some(value));
    }

    #[test]
    fn set_typed_get_typed_round_trip_bool() {
        let key: AnnotationKey<bool> = AnnotationKey::new("test_bool", TypeTag::Bool);
        let mut bag = Annotations::new();
        bag.set(&key, &true);
        assert_eq!(bag.get(&key), Some(true));
    }

    #[test]
    fn set_typed_get_typed_round_trip_hashmap_string_vec_string() {
        let key: AnnotationKey<HashMap<String, Vec<String>>> =
            AnnotationKey::new("test_map", TypeTag::HashMapStringVecString);
        let mut bag = Annotations::new();
        let mut map = HashMap::new();
        map.insert(
            "fruits".to_owned(),
            vec!["apple".to_owned(), "banana".to_owned()],
        );
        map.insert("vegs".to_owned(), vec!["carrot".to_owned()]);
        bag.set_map(&key, &map);
        let retrieved = bag.get(&key).expect("should deserialize");
        assert_eq!(retrieved, map);
    }

    #[test]
    fn set_typed_get_typed_round_trip_vec_string() {
        let key: AnnotationKey<Vec<String>> = AnnotationKey::new("test_vec", TypeTag::VecString);
        let mut bag = Annotations::new();
        let value = vec!["one".to_owned(), "two".to_owned(), "three".to_owned()];
        bag.set(&key, &value);
        assert_eq!(bag.get(&key), Some(value));
    }

    #[test]
    fn get_typed_returns_none_when_tag_does_not_match() {
        let string_key: AnnotationKey<String> = AnnotationKey::new("shared_name", TypeTag::String);
        let bool_key: AnnotationKey<bool> = AnnotationKey::new("shared_name", TypeTag::Bool);

        let mut bag = Annotations::new();
        bag.set(&string_key, &"hello".to_owned());

        // Reading with the wrong type tag should return None.
        assert_eq!(bag.get(&bool_key), None);
    }

    #[test]
    fn has_typed_returns_true_and_false_correctly() {
        let key: AnnotationKey<u32> = AnnotationKey::new("counter", TypeTag::U32);
        let mut bag = Annotations::new();

        assert!(!bag.has(&key));
        bag.set(&key, &42u32);
        assert!(bag.has(&key));
    }

    #[test]
    fn remove_typed_removes_the_entry() {
        let key: AnnotationKey<u32> = AnnotationKey::new("counter", TypeTag::U32);
        let mut bag = Annotations::new();

        bag.set(&key, &42u32);
        assert!(bag.has(&key));

        let removed = bag.remove(&key);
        assert!(removed);
        assert!(!bag.has(&key));
        assert_eq!(bag.get(&key), None);

        // Removing again returns false.
        assert!(!bag.remove(&key));
    }
}
