//! Tests for the Annotations bag type and SymbolFlow annotation type.

mod annotations {
    use serde::{Deserialize, Serialize};
    use soll_core::annotations::{Annotation, AnnotationKey, Annotations, TypeTag};

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct TestPayload {
        name: String,
        count: u32,
    }

    impl soll_core::annotations::OrderedPayload for TestPayload {}

    /// Local test key for a `TestPayload` value.
    ///
    /// Re-uses [`TypeTag::GhaJobInfo`] as a stand-in since there is no
    /// dedicated tag for test-only types; this is safe because these tests
    /// never mix annotation types within the same bag.
    const TEST_KEY: AnnotationKey<TestPayload> = AnnotationKey::new("test", TypeTag::GhaJobInfo);

    /// Local test key for a `u32` value.
    const U32_KEY: AnnotationKey<u32> = AnnotationKey::new("key", TypeTag::U32);

    /// Local test key named `"alpha"` for a `u32` value.
    const ALPHA_KEY: AnnotationKey<u32> = AnnotationKey::new("alpha", TypeTag::U32);

    /// Local test key named `"beta"` for a `u32` value.
    const BETA_KEY: AnnotationKey<u32> = AnnotationKey::new("beta", TypeTag::U32);

    /// Local test key named `"a"` for a `u32` value.
    const A_KEY: AnnotationKey<u32> = AnnotationKey::new("a", TypeTag::U32);

    /// Local test key named `"b"` for a `u32` value.
    const B_KEY: AnnotationKey<u32> = AnnotationKey::new("b", TypeTag::U32);

    /// Local test key named `"num"` for a `u32` value.
    const NUM_KEY: AnnotationKey<u32> = AnnotationKey::new("num", TypeTag::U32);

    /// Local test key named `"flag"` for a `bool` value.
    const FLAG_KEY: AnnotationKey<bool> = AnnotationKey::new("flag", TypeTag::Bool);

    /// Local test key named `"present"` for a `bool` value.
    const PRESENT_KEY: AnnotationKey<bool> = AnnotationKey::new("present", TypeTag::Bool);

    /// Local test key named `"absent"` for a `bool` value (never stored).
    const ABSENT_KEY: AnnotationKey<bool> = AnnotationKey::new("absent", TypeTag::Bool);

    /// Local test key named `"missing"` for a `u32` value (never stored).
    const MISSING_KEY: AnnotationKey<u32> = AnnotationKey::new("missing", TypeTag::U32);

    /// Local test key named `"x"` for a `u32` value.
    const X_KEY: AnnotationKey<u32> = AnnotationKey::new("x", TypeTag::U32);

    /// Local test key named `"y"` for a `u32` value.
    const Y_KEY: AnnotationKey<u32> = AnnotationKey::new("y", TypeTag::U32);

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
        bag.set(&TEST_KEY, &payload);
        let retrieved: Option<TestPayload> = bag.get(&TEST_KEY);
        assert_eq!(retrieved, Some(payload));
    }

    #[test]
    fn get_missing_key_returns_none() {
        let bag = Annotations::new();
        let result: Option<TestPayload> = bag.get(&TEST_KEY);
        assert!(result.is_none());
    }

    #[test]
    fn get_with_wrong_type_returns_none() {
        let mut bag = Annotations::new();
        bag.set(&U32_KEY, &42u32);
        // Try to read as a different struct type — should fail gracefully
        // because the TypeTag discriminant won't match.
        let result: Option<TestPayload> = bag.get(&TEST_KEY);
        assert!(result.is_none());
    }

    #[test]
    fn set_overwrites_existing_key() {
        let mut bag = Annotations::new();
        bag.set(&U32_KEY, &1u32);
        bag.set(&U32_KEY, &2u32);
        assert_eq!(bag.len(), 1);
        assert_eq!(bag.get(&U32_KEY), Some(2u32));
    }

    #[test]
    fn has_returns_true_for_present_key() {
        let mut bag = Annotations::new();
        bag.set(&PRESENT_KEY, &true);
        assert!(bag.has(&PRESENT_KEY));
        assert!(!bag.has(&ABSENT_KEY));
    }

    #[test]
    fn remove_returns_true_on_success() {
        let mut bag = Annotations::new();
        bag.set(&U32_KEY, &1u32);
        assert!(bag.remove(&U32_KEY));
        assert!(!bag.has(&U32_KEY));
        assert!(bag.is_empty());
    }

    #[test]
    fn remove_returns_false_for_missing_key() {
        let mut bag = Annotations::new();
        assert!(!bag.remove(&MISSING_KEY));
    }

    #[test]
    fn keys_returns_all_keys() {
        let mut bag = Annotations::new();
        bag.set(&ALPHA_KEY, &1u32);
        bag.set(&BETA_KEY, &2u32);
        let mut keys: Vec<&str> = bag.keys().collect();
        keys.sort();
        assert_eq!(keys, vec!["alpha", "beta"]);
    }

    #[test]
    fn len_reflects_distinct_keys() {
        let mut bag = Annotations::new();
        bag.set(&A_KEY, &1u32);
        bag.set(&B_KEY, &2u32);
        bag.set(&A_KEY, &3u32); // overwrite
        assert_eq!(bag.len(), 2);
    }

    #[test]
    fn merge_adds_new_keys() {
        let mut bag1 = Annotations::new();
        bag1.set(&A_KEY, &1u32);

        let mut bag2 = Annotations::new();
        bag2.set(&B_KEY, &2u32);

        bag1.merge(bag2);
        assert_eq!(bag1.len(), 2);
        assert_eq!(bag1.get(&A_KEY), Some(1u32));
        assert_eq!(bag1.get(&B_KEY), Some(2u32));
    }

    #[test]
    fn merge_overwrites_existing_keys() {
        let mut bag1 = Annotations::new();
        bag1.set(&U32_KEY, &1u32);

        let mut bag2 = Annotations::new();
        bag2.set(&U32_KEY, &99u32);

        bag1.merge(bag2);
        assert_eq!(bag1.len(), 1);
        assert_eq!(bag1.get(&U32_KEY), Some(99u32));
    }

    #[test]
    fn raw_entries_returns_all_entries() {
        let mut bag = Annotations::new();
        bag.set(&X_KEY, &10u32);
        bag.set(&Y_KEY, &20u32);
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
        bag.set(&NUM_KEY, &42u32);
        bag.set(&FLAG_KEY, &true);

        let bytes = postcard::to_allocvec(&bag).unwrap();
        let round: Annotations = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(round.get(&NUM_KEY), Some(42u32));
        assert_eq!(round.get(&FLAG_KEY), Some(true));
    }

    #[test]
    fn clone_produces_independent_copy() {
        let mut original = Annotations::new();
        original.set(&U32_KEY, &1u32);

        let mut cloned = original.clone();
        cloned.set(&U32_KEY, &2u32);

        assert_eq!(original.get(&U32_KEY), Some(1u32));
        assert_eq!(cloned.get(&U32_KEY), Some(2u32));
    }
}

mod symbol_flow {
    use soll_core::annotations::Annotations;
    use soll_core::ids::SymbolId;
    use soll_core::interner::Interner;
    use soll_core::symbol_flow::{SymbolFlow, SYMBOL_FLOW};

    fn make_symbol(interner: &mut Interner, name: &str) -> SymbolId {
        SymbolId::new(interner.intern(name))
    }

    #[test]
    fn symbol_flow_key_is_symbols() {
        assert_eq!(SYMBOL_FLOW.name, "symbols");
    }

    #[test]
    fn named_constructor() {
        let mut interner = Interner::new();
        let a = make_symbol(&mut interner, "a");
        let b = make_symbol(&mut interner, "b");
        let flow = SymbolFlow::named(vec![a, b]);
        assert!(!flow.is_wildcard);
        assert_eq!(flow.names.len(), 2);
        assert!(!flow.is_file_level());
    }

    #[test]
    fn wildcard_constructor() {
        let flow = SymbolFlow::wildcard();
        assert!(flow.is_wildcard);
        assert!(flow.names.is_empty());
        assert!(!flow.is_file_level());
    }

    #[test]
    fn file_level_constructor() {
        let flow = SymbolFlow::file_level();
        assert!(!flow.is_wildcard);
        assert!(flow.names.is_empty());
        assert!(flow.is_file_level());
    }

    #[test]
    fn overlaps_named_intersection() {
        let mut interner = Interner::new();
        let a = make_symbol(&mut interner, "a");
        let b = make_symbol(&mut interner, "b");
        let c = make_symbol(&mut interner, "c");

        let flow1 = SymbolFlow::named(vec![a, b]);
        let flow2 = SymbolFlow::named(vec![b, c]);
        assert!(flow1.overlaps(&flow2));
    }

    #[test]
    fn overlaps_named_no_intersection() {
        let mut interner = Interner::new();
        let a = make_symbol(&mut interner, "a");
        let c = make_symbol(&mut interner, "c");

        let flow1 = SymbolFlow::named(vec![a]);
        let flow2 = SymbolFlow::named(vec![c]);
        assert!(!flow1.overlaps(&flow2));
    }

    #[test]
    fn overlaps_wildcard_always_true() {
        let mut interner = Interner::new();
        let a = make_symbol(&mut interner, "a");

        let wild = SymbolFlow::wildcard();
        let named = SymbolFlow::named(vec![a]);
        assert!(wild.overlaps(&named));
        assert!(named.overlaps(&wild));
        assert!(wild.overlaps(&SymbolFlow::wildcard()));
    }

    #[test]
    fn overlaps_file_level_always_false() {
        let mut interner = Interner::new();
        let a = make_symbol(&mut interner, "a");

        let fl = SymbolFlow::file_level();
        let named = SymbolFlow::named(vec![a]);
        assert!(!fl.overlaps(&named));
        assert!(!named.overlaps(&fl));
        assert!(!fl.overlaps(&SymbolFlow::file_level()));
    }

    #[test]
    fn overlaps_wildcard_vs_file_level() {
        let wild = SymbolFlow::wildcard();
        let fl = SymbolFlow::file_level();
        // Wildcard overrides file-level — any wildcard returns true.
        assert!(wild.overlaps(&fl));
        assert!(fl.overlaps(&wild));
    }

    #[test]
    fn symbol_flow_serializable_via_postcard() {
        let mut interner = Interner::new();
        let a = make_symbol(&mut interner, "a");
        let flow = SymbolFlow::named(vec![a]);
        let bytes = postcard::to_allocvec(&flow).unwrap();
        let round: SymbolFlow = postcard::from_bytes(&bytes).unwrap();
        assert_eq!(round.names.len(), 1);
        assert!(!round.is_wildcard);
    }

    #[test]
    fn symbol_flow_round_trips_through_annotations() {
        let mut interner = Interner::new();
        let a = make_symbol(&mut interner, "a");
        let flow = SymbolFlow::named(vec![a]);

        let mut bag = Annotations::new();
        bag.set(&SYMBOL_FLOW, &flow);

        let retrieved: Option<SymbolFlow> = bag.get(&SYMBOL_FLOW);
        assert!(retrieved.is_some());
        let retrieved = retrieved.unwrap();
        assert_eq!(retrieved.names.len(), 1);
        assert!(!retrieved.is_wildcard);
    }
}
