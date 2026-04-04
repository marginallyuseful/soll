mod store_types {
    use filescope_store::{
        CachedDynamicImportRecord, CachedExportKind, CachedExportRecord, CachedExportedName,
        CachedFileCategory, CachedFileFact, CachedImportRecord, CachedImportedName, CachedLanguage,
        CachedSpan, CachedTestCaseKind, CachedTestCaseRecord,
    };

    #[test]
    fn fully_populated_round_trip() {
        let fact = CachedFileFact {
            path: "src/components/Button.tsx".to_string(),
            content_hash: [0xDE, 0xAD, 0xBE, 0xEF, 0xCA, 0xFE, 0xBA, 0xBE],
            category: CachedFileCategory::Source(CachedLanguage::TypeScriptReact),
            imports: vec![
                CachedImportRecord {
                    specifier: "react".to_string(),
                    names: vec![CachedImportedName {
                        local: "useState".to_string(),
                        imported: "useState".to_string(),
                    }],
                    default: Some("React".to_string()),
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: false,
                    span: CachedSpan { start: 0, end: 42 },
                },
                CachedImportRecord {
                    specifier: "./styles".to_string(),
                    names: vec![],
                    default: None,
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: true,
                    span: CachedSpan { start: 43, end: 67 },
                },
                CachedImportRecord {
                    specifier: "./types".to_string(),
                    names: vec![CachedImportedName {
                        local: "ButtonProps".to_string(),
                        imported: "ButtonProps".to_string(),
                    }],
                    default: None,
                    namespace: None,
                    is_type_only: true,
                    is_side_effect: false,
                    span: CachedSpan {
                        start: 68,
                        end: 110,
                    },
                },
            ],
            exports: vec![
                CachedExportRecord {
                    kind: CachedExportKind::Named,
                    names: vec![CachedExportedName {
                        local: "Button".to_string(),
                        exported: "Button".to_string(),
                    }],
                    is_type_only: false,
                    span: CachedSpan {
                        start: 200,
                        end: 250,
                    },
                },
                CachedExportRecord {
                    kind: CachedExportKind::Default,
                    names: vec![],
                    is_type_only: false,
                    span: CachedSpan {
                        start: 251,
                        end: 280,
                    },
                },
                CachedExportRecord {
                    kind: CachedExportKind::ReExportNamed {
                        source: "./utils".to_string(),
                    },
                    names: vec![CachedExportedName {
                        local: "helper".to_string(),
                        exported: "helper".to_string(),
                    }],
                    is_type_only: false,
                    span: CachedSpan {
                        start: 281,
                        end: 320,
                    },
                },
                CachedExportRecord {
                    kind: CachedExportKind::ReExportWildcard {
                        source: "./constants".to_string(),
                    },
                    names: vec![],
                    is_type_only: false,
                    span: CachedSpan {
                        start: 321,
                        end: 350,
                    },
                },
                CachedExportRecord {
                    kind: CachedExportKind::ReExportNamespace {
                        source: "./icons".to_string(),
                        namespace: "Icons".to_string(),
                    },
                    names: vec![],
                    is_type_only: true,
                    span: CachedSpan {
                        start: 351,
                        end: 390,
                    },
                },
            ],
            dynamic_imports: vec![CachedDynamicImportRecord {
                specifier: "./lazy-component".to_string(),
                span: CachedSpan {
                    start: 400,
                    end: 430,
                },
            }],
            test_cases: vec![
                CachedTestCaseRecord {
                    kind: CachedTestCaseKind::Describe,
                    name: "Button component".to_string(),
                    symbols_used: vec!["Button".to_string(), "React".to_string()],
                    span: CachedSpan {
                        start: 500,
                        end: 800,
                    },
                },
                CachedTestCaseRecord {
                    kind: CachedTestCaseKind::It,
                    name: "renders correctly".to_string(),
                    symbols_used: vec!["Button".to_string()],
                    span: CachedSpan {
                        start: 520,
                        end: 600,
                    },
                },
                CachedTestCaseRecord {
                    kind: CachedTestCaseKind::Test,
                    name: "handles click".to_string(),
                    symbols_used: vec!["Button".to_string(), "useState".to_string()],
                    span: CachedSpan {
                        start: 601,
                        end: 750,
                    },
                },
            ],
        };

        let bytes = postcard::to_allocvec(&fact).expect("serialization should succeed");
        let deserialized: CachedFileFact =
            postcard::from_bytes(&bytes).expect("deserialization should succeed");

        assert_eq!(fact, deserialized);
    }

    #[test]
    fn empty_fact_round_trip() {
        let fact = CachedFileFact {
            path: String::new(),
            content_hash: [0; 8],
            category: CachedFileCategory::Unknown,
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            test_cases: vec![],
        };

        let bytes = postcard::to_allocvec(&fact).expect("serialization should succeed");
        let deserialized: CachedFileFact =
            postcard::from_bytes(&bytes).expect("deserialization should succeed");

        assert_eq!(fact, deserialized);
    }
}
