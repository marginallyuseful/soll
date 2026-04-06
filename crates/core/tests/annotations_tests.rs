//! Tests for the Annotations bag type and SymbolFlow annotation type.

mod annotations {
    use filescope_core::annotations::{Annotation, Annotations};
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct TestPayload {
        name: String,
        count: u32,
    }

    #[test]
    fn new_is_empty() {
        let bag = Annotations::new();
        assert!(bag.is_empty());
        assert_eq!(bag.len(), 0);
    }

    #[test]
    fn default_is_empty() {
        let bag = Annotations::default();
        assert!(bag.is_empty());
    }

    #[test]
    fn set_and_get_round_trips() {
        let mut bag = Annotations::new();
        let payload = TestPayload {
            name: "hello".into(),
            count: 42,
        };
        bag.set("test", &payload);
        let retrieved: Option<TestPayload> = bag.get("test");
        assert_eq!(retrieved, Some(payload));
    }

    #[test]
    fn get_missing_key_returns_none() {
        let bag = Annotations::new();
        let result: Option<TestPayload> = bag.get("nonexistent");
        assert!(result.is_none());
    }

    #[test]
    fn get_with_wrong_type_returns_none() {
        let mut bag = Annotations::new();
        bag.set("key", &42u32);
        // Try to read as a different struct type — should fail gracefully.
        let result: Option<TestPayload> = bag.get("key");
        assert!(result.is_none());
    }

    #[test]
    fn set_overwrites_existing_key() {
        let mut bag = Annotations::new();
        bag.set("key", &1u32);
        bag.set("key", &2u32);
        assert_eq!(bag.len(), 1);
        assert_eq!(bag.get::<u32>("key"), Some(2));
    }

    #[test]
    fn has_returns_true_for_present_key() {
        let mut bag = Annotations::new();
        bag.set("present", &true);
        assert!(bag.has("present"));
        assert!(!bag.has("absent"));
    }

    #[test]
    fn remove_returns_true_on_success() {
        let mut bag = Annotations::new();
        bag.set("key", &1u32);
        assert!(bag.remove("key"));
        assert!(!bag.has("key"));
        assert!(bag.is_empty());
    }

    #[test]
    fn remove_returns_false_for_missing_key() {
        let mut bag = Annotations::new();
        assert!(!bag.remove("missing"));
    }

    #[test]
    fn keys_returns_all_keys() {
        let mut bag = Annotations::new();
        bag.set("alpha", &1u32);
        bag.set("beta", &2u32);
        let mut keys: Vec<&str> = bag.keys().collect();
        keys.sort();
        assert_eq!(keys, vec!["alpha", "beta"]);
    }

    #[test]
    fn len_reflects_distinct_keys() {
        let mut bag = Annotations::new();
        bag.set("a", &1u32);
        bag.set("b", &2u32);
        bag.set("a", &3u32); // overwrite
        assert_eq!(bag.len(), 2);
    }

    #[test]
    fn merge_adds_new_keys() {
        let mut bag1 = Annotations::new();
        bag1.set("a", &1u32);

        let mut bag2 = Annotations::new();
        bag2.set("b", &2u32);

        bag1.merge(bag2);
        assert_eq!(bag1.len(), 2);
        assert_eq!(bag1.get::<u32>("a"), Some(1));
        assert_eq!(bag1.get::<u32>("b"), Some(2));
    }

    #[test]
    fn merge_overwrites_existing_keys() {
        let mut bag1 = Annotations::new();
        bag1.set("key", &1u32);

        let mut bag2 = Annotations::new();
        bag2.set("key", &99u32);

        bag1.merge(bag2);
        assert_eq!(bag1.len(), 1);
        assert_eq!(bag1.get::<u32>("key"), Some(99));
    }

    #[test]
    fn raw_entries_returns_all_entries() {
        let mut bag = Annotations::new();
        bag.set("x", &10u32);
        bag.set("y", &20u32);
        let entries = bag.raw_entries();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].key, "x");
        assert_eq!(entries[1].key, "y");
    }

    #[test]
    fn annotation_struct_is_serializable() {
        let ann = Annotation {
            key: "test".into(),
            value: vec![1, 2, 3],
        };
        let bytes = postcard::to_allocvec(&ann).unwrap();
        let round: Annotation = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(round.key, "test");
        assert_eq!(round.value, vec![1, 2, 3]);
    }

    #[test]
    fn annotations_bag_is_serializable() {
        let mut bag = Annotations::new();
        bag.set("num", &42u32);
        bag.set("flag", &true);

        let bytes = postcard::to_allocvec(&bag).unwrap();
        let round: Annotations = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(round.get::<u32>("num"), Some(42));
        assert_eq!(round.get::<bool>("flag"), Some(true));
    }

    #[test]
    fn clone_produces_independent_copy() {
        let mut original = Annotations::new();
        original.set("key", &1u32);

        let mut cloned = original.clone();
        cloned.set("key", &2u32);

        assert_eq!(original.get::<u32>("key"), Some(1));
        assert_eq!(cloned.get::<u32>("key"), Some(2));
    }
}
