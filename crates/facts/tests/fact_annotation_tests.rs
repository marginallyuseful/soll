//! Tests for fact annotations, AstRequirement, and collector fingerprinting.

mod fact_annotations {
    use soll_core::annotations::{AnnotationKey, Annotations, TypeTag};
    use soll_core::category::FileCategory;
    use soll_core::path::RootRelativePath;
    use soll_core::{FileId, Interner};
    use soll_facts::custom::registry::FactCollectorRegistry;
    use soll_facts::custom::traits::AstRequirement;
    use soll_facts::types::{ContentHash, FileFact};
    use soll_parser::types::ParsedFile;
    use soll_store::types::CachedAnnotation;

    const TEST_U32: AnnotationKey<u32> = AnnotationKey::new("test_key", TypeTag::U32);
    const KEY1_BOOL: AnnotationKey<bool> = AnnotationKey::new("key1", TypeTag::Bool);
    const KEY2_U32: AnnotationKey<u32> = AnnotationKey::new("key2", TypeTag::U32);

    #[test]
    fn file_fact_has_annotations_field() {
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("src/a.ts"));
        let fact = FileFact {
            file_id,
            path: RootRelativePath::new("src/a.ts"),
            category: FileCategory::Source(soll_core::Language::TypeScript),
            content_hash: ContentHash::from_bytes(b"test"),
            parsed: ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                annotations: Annotations::new(),
            },
            annotations: Annotations::new(),
        };
        assert!(fact.annotations.is_empty());
    }

    #[test]
    fn file_fact_annotations_round_trip() {
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("src/a.ts"));
        let mut annotations = Annotations::new();
        annotations.set(&TEST_U32, &42u32);

        let fact = FileFact {
            file_id,
            path: RootRelativePath::new("src/a.ts"),
            category: FileCategory::Source(soll_core::Language::TypeScript),
            content_hash: ContentHash::from_bytes(b"test"),
            parsed: ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                annotations: Annotations::new(),
            },
            annotations,
        };

        assert_eq!(fact.annotations.get(&TEST_U32), Some(42));
    }

    #[test]
    fn cached_annotation_stores_key_and_value() {
        let cached = CachedAnnotation {
            key: "test".to_owned(),
            value: vec![42],
        };
        assert_eq!(cached.key, "test");
        assert_eq!(cached.value, vec![42]);
    }

    #[test]
    fn cache_round_trip_preserves_annotations() {
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("src/a.ts"));
        let mut annotations = Annotations::new();
        annotations.set(&KEY1_BOOL, &true);
        annotations.set(&KEY2_U32, &99u32);

        let fact = FileFact {
            file_id,
            path: RootRelativePath::new("src/a.ts"),
            category: FileCategory::Source(soll_core::Language::TypeScript),
            content_hash: ContentHash::from_bytes(b"test"),
            parsed: ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                annotations: Annotations::new(),
            },
            annotations,
        };

        let cached = soll_facts::cache_convert::to_cached(&fact, &interner, &[0u8; 8]);
        assert_eq!(cached.annotations.len(), 2);

        let mut new_interner = Interner::new();
        let restored = soll_facts::cache_convert::from_cached(&cached, &mut new_interner);
        assert_eq!(restored.annotations.get(&KEY1_BOOL), Some(true));
        assert_eq!(restored.annotations.get(&KEY2_U32), Some(99));
    }

    #[test]
    fn ast_requirement_none_less_than_full_ast() {
        assert!(AstRequirement::None < AstRequirement::FullAst);
    }

    #[test]
    fn ast_requirement_ordering() {
        let reqs = vec![AstRequirement::FullAst, AstRequirement::None];
        let max = reqs.into_iter().max().unwrap();
        assert_eq!(max, AstRequirement::FullAst);
    }

    #[test]
    fn empty_registry_max_ast_requirement_is_none() {
        let registry = FactCollectorRegistry::new();
        assert_eq!(registry.max_ast_requirement(), AstRequirement::None);
    }

    #[test]
    fn default_registry_max_ast_requirement_is_full_ast() {
        let registry = FactCollectorRegistry::new().with_defaults();
        assert_eq!(registry.max_ast_requirement(), AstRequirement::FullAst);
    }

    #[test]
    fn collector_output_has_annotations_field() {
        use soll_facts::custom::traits::CollectorOutput;
        let output = CollectorOutput::default();
        assert!(output.annotations.is_empty());
        assert!(output.import_actions.is_empty());
    }
}

mod collector_fingerprint {
    use soll_facts::custom::registry::FactCollectorRegistry;

    #[test]
    fn empty_registry_fingerprint_is_deterministic() {
        let r1 = FactCollectorRegistry::new();
        let r2 = FactCollectorRegistry::new();
        assert_eq!(r1.fingerprint(), r2.fingerprint());
    }

    #[test]
    fn default_registry_fingerprint_is_deterministic() {
        let r1 = FactCollectorRegistry::new().with_defaults();
        let r2 = FactCollectorRegistry::new().with_defaults();
        assert_eq!(r1.fingerprint(), r2.fingerprint());
    }

    #[test]
    fn empty_and_default_fingerprints_differ() {
        let empty = FactCollectorRegistry::new();
        let defaults = FactCollectorRegistry::new().with_defaults();
        assert_ne!(
            empty.fingerprint(),
            defaults.fingerprint(),
            "empty vs default collector sets must produce different fingerprints"
        );
    }

    #[test]
    fn fingerprint_is_eight_bytes() {
        let registry = FactCollectorRegistry::new().with_defaults();
        let fp = registry.fingerprint();
        assert_eq!(fp.len(), 8);
    }

    #[test]
    fn fingerprint_not_all_zeros_when_collectors_present() {
        let registry = FactCollectorRegistry::new().with_defaults();
        let fp = registry.fingerprint();
        assert_ne!(
            fp, [0u8; 8],
            "fingerprint with collectors should not be all zeros"
        );
    }

    #[test]
    fn cached_fact_stores_collector_fingerprint() {
        use soll_store::types::{CachedFileCategory, CachedFileFact};

        let registry = FactCollectorRegistry::new().with_defaults();
        let fp = registry.fingerprint();

        let fact = CachedFileFact {
            path: "src/a.ts".to_owned(),
            content_hash: [0u8; 8],
            category: CachedFileCategory::Unknown,
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            annotations: vec![],
            collector_fingerprint: fp,
        };

        assert_eq!(fact.collector_fingerprint, fp);
    }
}
