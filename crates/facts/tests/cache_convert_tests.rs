//! Tests for bidirectional FileFact ↔ CachedFileFact conversion.

mod cache_convert {
    use filescope_core::category::{DataLanguage, FileCategory, Language};
    use filescope_core::interner::Interner;
    use filescope_core::path::RootRelativePath;
    use filescope_core::{FileId, ModuleSpecifier, Span, SymbolId};
    use filescope_facts::cache_convert::{from_cached, to_cached};
    use filescope_facts::types::{ContentHash, FileFact};
    use filescope_parser::types::{
        DynamicImportRecord, ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName,
        ParsedFile, TestCaseKind, TestCaseRecord,
    };

    /// Helper: build a fully-populated FileFact with diverse import/export/test data.
    fn build_rich_fact(interner: &mut Interner) -> FileFact {
        let path_str = "src/components/Button.tsx";
        let file_id = FileId::new(interner.intern(path_str));

        let specifier_react = ModuleSpecifier::new(interner.intern("react"));
        let specifier_utils = ModuleSpecifier::new(interner.intern("./utils"));
        let specifier_styles = ModuleSpecifier::new(interner.intern("./styles"));
        let specifier_types = ModuleSpecifier::new(interner.intern("./types"));
        let specifier_icons = ModuleSpecifier::new(interner.intern("./icons"));
        let specifier_lazy = ModuleSpecifier::new(interner.intern("./LazyComponent"));

        let sym_use_state = SymbolId::new(interner.intern("useState"));
        let sym_use_effect = SymbolId::new(interner.intern("useEffect"));
        let sym_react = SymbolId::new(interner.intern("React"));
        let sym_ns = SymbolId::new(interner.intern("Styles"));
        let sym_helper = SymbolId::new(interner.intern("helper"));
        let sym_format = SymbolId::new(interner.intern("format"));
        let sym_button = SymbolId::new(interner.intern("Button"));
        let sym_icon_ns = SymbolId::new(interner.intern("Icons"));

        FileFact {
            file_id,
            path: RootRelativePath::new(path_str),
            category: FileCategory::Source(Language::TypeScriptReact),
            content_hash: ContentHash([0xDE, 0xAD, 0xBE, 0xEF, 0xCA, 0xFE, 0xBA, 0xBE]),
            parsed: ParsedFile {
                file_id,
                imports: vec![
                    // Named imports: import { useState, useEffect } from "react"
                    ImportRecord {
                        specifier: specifier_react,
                        names: vec![
                            ImportedName {
                                local: sym_use_state,
                                imported: sym_use_state,
                            },
                            ImportedName {
                                local: sym_use_effect,
                                imported: sym_use_effect,
                            },
                        ],
                        default: None,
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: false,
                        span: Span { start: 0, end: 50 },
                    },
                    // Default import: import React from "react"
                    ImportRecord {
                        specifier: specifier_react,
                        names: vec![],
                        default: Some(sym_react),
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: false,
                        span: Span { start: 51, end: 80 },
                    },
                    // Namespace import: import * as Styles from "./styles"
                    ImportRecord {
                        specifier: specifier_styles,
                        names: vec![],
                        default: None,
                        namespace: Some(sym_ns),
                        is_type_only: false,
                        is_side_effect: false,
                        span: Span {
                            start: 81,
                            end: 120,
                        },
                    },
                    // Type-only import: import type { helper } from "./utils"
                    ImportRecord {
                        specifier: specifier_utils,
                        names: vec![ImportedName {
                            local: sym_helper,
                            imported: sym_helper,
                        }],
                        default: None,
                        namespace: None,
                        is_type_only: true,
                        is_side_effect: false,
                        span: Span {
                            start: 121,
                            end: 160,
                        },
                    },
                    // Side-effect import: import "./styles"
                    ImportRecord {
                        specifier: specifier_styles,
                        names: vec![],
                        default: None,
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: true,
                        span: Span {
                            start: 161,
                            end: 180,
                        },
                    },
                ],
                exports: vec![
                    // Named export: export { helper as format }
                    ExportRecord {
                        kind: ExportKind::Named,
                        names: vec![ExportedName {
                            local: sym_helper,
                            exported: sym_format,
                        }],
                        is_type_only: false,
                        span: Span {
                            start: 200,
                            end: 230,
                        },
                    },
                    // Default export
                    ExportRecord {
                        kind: ExportKind::Default,
                        names: vec![ExportedName {
                            local: sym_button,
                            exported: sym_button,
                        }],
                        is_type_only: false,
                        span: Span {
                            start: 231,
                            end: 260,
                        },
                    },
                    // Re-export named: export { helper } from "./utils"
                    ExportRecord {
                        kind: ExportKind::ReExportNamed {
                            source: specifier_utils,
                        },
                        names: vec![ExportedName {
                            local: sym_helper,
                            exported: sym_helper,
                        }],
                        is_type_only: false,
                        span: Span {
                            start: 261,
                            end: 300,
                        },
                    },
                    // Re-export wildcard: export * from "./types"
                    ExportRecord {
                        kind: ExportKind::ReExportWildcard {
                            source: specifier_types,
                        },
                        names: vec![],
                        is_type_only: false,
                        span: Span {
                            start: 301,
                            end: 330,
                        },
                    },
                    // Re-export namespace: export * as Icons from "./icons"
                    ExportRecord {
                        kind: ExportKind::ReExportNamespace {
                            source: specifier_icons,
                            namespace: sym_icon_ns,
                        },
                        names: vec![],
                        is_type_only: false,
                        span: Span {
                            start: 331,
                            end: 370,
                        },
                    },
                    // Type-only re-export
                    ExportRecord {
                        kind: ExportKind::ReExportNamed {
                            source: specifier_types,
                        },
                        names: vec![ExportedName {
                            local: sym_helper,
                            exported: sym_format,
                        }],
                        is_type_only: true,
                        span: Span {
                            start: 371,
                            end: 410,
                        },
                    },
                ],
                dynamic_imports: vec![DynamicImportRecord {
                    specifier: specifier_lazy,
                    span: Span {
                        start: 500,
                        end: 540,
                    },
                }],
                test_cases: vec![
                    TestCaseRecord {
                        kind: TestCaseKind::Describe,
                        name: "Button component".to_owned(),
                        symbols_used: vec![sym_button],
                        span: Span {
                            start: 600,
                            end: 800,
                        },
                    },
                    TestCaseRecord {
                        kind: TestCaseKind::It,
                        name: "renders correctly".to_owned(),
                        symbols_used: vec![sym_button, sym_react],
                        span: Span {
                            start: 620,
                            end: 700,
                        },
                    },
                    TestCaseRecord {
                        kind: TestCaseKind::Test,
                        name: "handles click".to_owned(),
                        symbols_used: vec![],
                        span: Span {
                            start: 710,
                            end: 790,
                        },
                    },
                ],
            },
        }
    }

    /// Round-trip: to_cached then from_cached with a fresh interner, verify strings match.
    #[test]
    fn round_trip_rich_fact_preserves_all_strings() {
        let mut orig_interner = Interner::new();
        let original = build_rich_fact(&mut orig_interner);

        let cached = to_cached(&original, &orig_interner);

        // Use a completely fresh interner for from_cached
        let mut fresh_interner = Interner::new();
        let restored = from_cached(&cached, &mut fresh_interner);

        // Path
        assert_eq!(restored.path.as_str(), original.path.as_str());

        // Content hash
        assert_eq!(restored.content_hash, original.content_hash);

        // Category
        assert_eq!(restored.category, original.category);

        // File ID resolves to the same string
        assert_eq!(
            fresh_interner.resolve(restored.file_id.0),
            orig_interner.resolve(original.file_id.0)
        );

        // Imports
        assert_eq!(restored.parsed.imports.len(), original.parsed.imports.len());
        for (r, o) in restored
            .parsed
            .imports
            .iter()
            .zip(original.parsed.imports.iter())
        {
            assert_eq!(
                fresh_interner.resolve(r.specifier.0),
                orig_interner.resolve(o.specifier.0)
            );
            assert_eq!(r.names.len(), o.names.len());
            for (rn, on) in r.names.iter().zip(o.names.iter()) {
                assert_eq!(
                    fresh_interner.resolve(rn.local.0),
                    orig_interner.resolve(on.local.0)
                );
                assert_eq!(
                    fresh_interner.resolve(rn.imported.0),
                    orig_interner.resolve(on.imported.0)
                );
            }
            assert_eq!(
                r.default.map(|s| fresh_interner.resolve(s.0)),
                o.default.map(|s| orig_interner.resolve(s.0))
            );
            assert_eq!(
                r.namespace.map(|s| fresh_interner.resolve(s.0)),
                o.namespace.map(|s| orig_interner.resolve(s.0))
            );
            assert_eq!(r.is_type_only, o.is_type_only);
            assert_eq!(r.is_side_effect, o.is_side_effect);
            assert_eq!(r.span, o.span);
        }

        // Exports
        assert_eq!(restored.parsed.exports.len(), original.parsed.exports.len());
        for (r, o) in restored
            .parsed
            .exports
            .iter()
            .zip(original.parsed.exports.iter())
        {
            // Compare export kind strings
            match (&r.kind, &o.kind) {
                (ExportKind::Named, ExportKind::Named) => {}
                (ExportKind::Default, ExportKind::Default) => {}
                (
                    ExportKind::ReExportNamed { source: rs },
                    ExportKind::ReExportNamed { source: os },
                ) => {
                    assert_eq!(fresh_interner.resolve(rs.0), orig_interner.resolve(os.0));
                }
                (
                    ExportKind::ReExportWildcard { source: rs },
                    ExportKind::ReExportWildcard { source: os },
                ) => {
                    assert_eq!(fresh_interner.resolve(rs.0), orig_interner.resolve(os.0));
                }
                (
                    ExportKind::ReExportNamespace {
                        source: rs,
                        namespace: rn,
                    },
                    ExportKind::ReExportNamespace {
                        source: os,
                        namespace: on,
                    },
                ) => {
                    assert_eq!(fresh_interner.resolve(rs.0), orig_interner.resolve(os.0));
                    assert_eq!(fresh_interner.resolve(rn.0), orig_interner.resolve(on.0));
                }
                _ => panic!("Export kind mismatch"),
            }
            assert_eq!(r.names.len(), o.names.len());
            for (rn, on) in r.names.iter().zip(o.names.iter()) {
                assert_eq!(
                    fresh_interner.resolve(rn.local.0),
                    orig_interner.resolve(on.local.0)
                );
                assert_eq!(
                    fresh_interner.resolve(rn.exported.0),
                    orig_interner.resolve(on.exported.0)
                );
            }
            assert_eq!(r.is_type_only, o.is_type_only);
            assert_eq!(r.span, o.span);
        }

        // Dynamic imports
        assert_eq!(
            restored.parsed.dynamic_imports.len(),
            original.parsed.dynamic_imports.len()
        );
        for (r, o) in restored
            .parsed
            .dynamic_imports
            .iter()
            .zip(original.parsed.dynamic_imports.iter())
        {
            assert_eq!(
                fresh_interner.resolve(r.specifier.0),
                orig_interner.resolve(o.specifier.0)
            );
            assert_eq!(r.span, o.span);
        }

        // Test cases
        assert_eq!(
            restored.parsed.test_cases.len(),
            original.parsed.test_cases.len()
        );
        for (r, o) in restored
            .parsed
            .test_cases
            .iter()
            .zip(original.parsed.test_cases.iter())
        {
            assert_eq!(r.kind, o.kind);
            assert_eq!(r.name, o.name);
            assert_eq!(r.symbols_used.len(), o.symbols_used.len());
            for (rs, os) in r.symbols_used.iter().zip(o.symbols_used.iter()) {
                assert_eq!(fresh_interner.resolve(rs.0), orig_interner.resolve(os.0));
            }
            assert_eq!(r.span, o.span);
        }
    }

    /// to_cached produces correct string values in the cached representation.
    #[test]
    fn to_cached_resolves_intern_ids_to_correct_strings() {
        let mut interner = Interner::new();
        let fact = build_rich_fact(&mut interner);
        let cached = to_cached(&fact, &interner);

        assert_eq!(cached.path, "src/components/Button.tsx");
        assert_eq!(
            cached.content_hash,
            [0xDE, 0xAD, 0xBE, 0xEF, 0xCA, 0xFE, 0xBA, 0xBE]
        );
        assert_eq!(
            cached.category,
            filescope_store::types::CachedFileCategory::Source(
                filescope_store::types::CachedLanguage::TypeScriptReact
            )
        );

        // First import: named imports from "react"
        assert_eq!(cached.imports[0].specifier, "react");
        assert_eq!(cached.imports[0].names.len(), 2);
        assert_eq!(cached.imports[0].names[0].local, "useState");
        assert_eq!(cached.imports[0].names[0].imported, "useState");
        assert_eq!(cached.imports[0].names[1].local, "useEffect");
        assert!(!cached.imports[0].is_type_only);
        assert!(!cached.imports[0].is_side_effect);

        // Default import
        assert_eq!(cached.imports[1].default, Some("React".to_owned()));

        // Namespace import
        assert_eq!(cached.imports[2].namespace, Some("Styles".to_owned()));

        // Type-only import
        assert!(cached.imports[3].is_type_only);

        // Side-effect import
        assert!(cached.imports[4].is_side_effect);

        // Dynamic import
        assert_eq!(cached.dynamic_imports[0].specifier, "./LazyComponent");

        // Test cases
        assert_eq!(cached.test_cases[0].name, "Button component");
        assert_eq!(cached.test_cases[0].symbols_used, vec!["Button"]);
        assert_eq!(cached.test_cases[1].symbols_used, vec!["Button", "React"]);
        assert!(cached.test_cases[2].symbols_used.is_empty());
    }

    /// Empty fact (no imports, exports, dynamic imports, test cases) round-trips correctly.
    #[test]
    fn empty_fact_round_trips() {
        let mut interner = Interner::new();
        let path_str = "empty.ts";
        let file_id = FileId::new(interner.intern(path_str));

        let empty_fact = FileFact {
            file_id,
            path: RootRelativePath::new(path_str),
            category: FileCategory::Unknown,
            content_hash: ContentHash([0; 8]),
            parsed: ParsedFile {
                file_id,
                imports: vec![],
                exports: vec![],
                dynamic_imports: vec![],
                test_cases: vec![],
            },
        };

        let cached = to_cached(&empty_fact, &interner);
        assert!(cached.imports.is_empty());
        assert!(cached.exports.is_empty());
        assert!(cached.dynamic_imports.is_empty());
        assert!(cached.test_cases.is_empty());
        assert_eq!(
            cached.category,
            filescope_store::types::CachedFileCategory::Unknown
        );

        let mut fresh = Interner::new();
        let restored = from_cached(&cached, &mut fresh);
        assert_eq!(restored.path.as_str(), "empty.ts");
        assert_eq!(restored.content_hash.0, [0; 8]);
        assert_eq!(restored.category, FileCategory::Unknown);
        assert!(restored.parsed.imports.is_empty());
        assert!(restored.parsed.exports.is_empty());
        assert!(restored.parsed.dynamic_imports.is_empty());
        assert!(restored.parsed.test_cases.is_empty());
    }

    /// All FileCategory variants survive the round-trip.
    #[test]
    fn all_category_variants_round_trip() {
        let categories = vec![
            FileCategory::Source(Language::TypeScript),
            FileCategory::Source(Language::TypeScriptReact),
            FileCategory::Source(Language::JavaScript),
            FileCategory::Source(Language::JavaScriptReact),
            FileCategory::Source(Language::Rust),
            FileCategory::Data(DataLanguage::Json),
            FileCategory::Data(DataLanguage::Yaml),
            FileCategory::Data(DataLanguage::Toml),
            FileCategory::Config,
            FileCategory::Unknown,
        ];

        for cat in categories {
            let mut interner = Interner::new();
            let file_id = FileId::new(interner.intern("test.ts"));
            let fact = FileFact {
                file_id,
                path: RootRelativePath::new("test.ts"),
                category: cat,
                content_hash: ContentHash([1; 8]),
                parsed: ParsedFile {
                    file_id,
                    imports: vec![],
                    exports: vec![],
                    dynamic_imports: vec![],
                    test_cases: vec![],
                },
            };
            let cached = to_cached(&fact, &interner);
            let mut fresh = Interner::new();
            let restored = from_cached(&cached, &mut fresh);
            assert_eq!(
                restored.category, cat,
                "Category {cat:?} did not round-trip"
            );
        }
    }

    /// All ExportKind variants survive the round-trip.
    #[test]
    fn all_export_kind_variants_round_trip() {
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("exports.ts"));
        let spec_a = ModuleSpecifier::new(interner.intern("./a"));
        let spec_b = ModuleSpecifier::new(interner.intern("./b"));
        let sym_ns = SymbolId::new(interner.intern("NS"));

        let kinds = vec![
            ExportKind::Named,
            ExportKind::Default,
            ExportKind::ReExportNamed { source: spec_a },
            ExportKind::ReExportWildcard { source: spec_a },
            ExportKind::ReExportNamespace {
                source: spec_b,
                namespace: sym_ns,
            },
        ];

        for (i, kind) in kinds.into_iter().enumerate() {
            let fact = FileFact {
                file_id,
                path: RootRelativePath::new("exports.ts"),
                category: FileCategory::Source(Language::TypeScript),
                content_hash: ContentHash([0; 8]),
                parsed: ParsedFile {
                    file_id,
                    imports: vec![],
                    exports: vec![ExportRecord {
                        kind,
                        names: vec![],
                        is_type_only: false,
                        span: Span { start: 0, end: 10 },
                    }],
                    dynamic_imports: vec![],
                    test_cases: vec![],
                },
            };

            let cached = to_cached(&fact, &interner);
            let mut fresh = Interner::new();
            let restored = from_cached(&cached, &mut fresh);

            // Verify the kind variant matches
            match (
                &restored.parsed.exports[0].kind,
                &fact.parsed.exports[0].kind,
            ) {
                (ExportKind::Named, ExportKind::Named) => {}
                (ExportKind::Default, ExportKind::Default) => {}
                (
                    ExportKind::ReExportNamed { source: rs },
                    ExportKind::ReExportNamed { source: os },
                ) => {
                    assert_eq!(
                        fresh.resolve(rs.0),
                        interner.resolve(os.0),
                        "ReExportNamed source mismatch at variant {i}"
                    );
                }
                (
                    ExportKind::ReExportWildcard { source: rs },
                    ExportKind::ReExportWildcard { source: os },
                ) => {
                    assert_eq!(
                        fresh.resolve(rs.0),
                        interner.resolve(os.0),
                        "ReExportWildcard source mismatch at variant {i}"
                    );
                }
                (
                    ExportKind::ReExportNamespace {
                        source: rs,
                        namespace: rn,
                    },
                    ExportKind::ReExportNamespace {
                        source: os,
                        namespace: on,
                    },
                ) => {
                    assert_eq!(fresh.resolve(rs.0), interner.resolve(os.0));
                    assert_eq!(fresh.resolve(rn.0), interner.resolve(on.0));
                }
                (r, o) => panic!("Export kind mismatch at variant {i}: {r:?} vs {o:?}"),
            }
        }
    }

    /// All TestCaseKind variants survive the round-trip.
    #[test]
    fn all_test_case_kind_variants_round_trip() {
        let kinds = vec![TestCaseKind::Describe, TestCaseKind::It, TestCaseKind::Test];

        for kind in kinds {
            let mut interner = Interner::new();
            let file_id = FileId::new(interner.intern("test.ts"));
            let fact = FileFact {
                file_id,
                path: RootRelativePath::new("test.ts"),
                category: FileCategory::Source(Language::TypeScript),
                content_hash: ContentHash([0; 8]),
                parsed: ParsedFile {
                    file_id,
                    imports: vec![],
                    exports: vec![],
                    dynamic_imports: vec![],
                    test_cases: vec![TestCaseRecord {
                        kind,
                        name: "test".to_owned(),
                        symbols_used: vec![],
                        span: Span { start: 0, end: 10 },
                    }],
                },
            };
            let cached = to_cached(&fact, &interner);
            let mut fresh = Interner::new();
            let restored = from_cached(&cached, &mut fresh);
            assert_eq!(restored.parsed.test_cases[0].kind, kind);
        }
    }

    /// Spans are preserved exactly through the round-trip.
    #[test]
    fn spans_preserved_through_round_trip() {
        let mut interner = Interner::new();
        let file_id = FileId::new(interner.intern("span.ts"));
        let spec = ModuleSpecifier::new(interner.intern("./mod"));

        let fact = FileFact {
            file_id,
            path: RootRelativePath::new("span.ts"),
            category: FileCategory::Source(Language::TypeScript),
            content_hash: ContentHash([0; 8]),
            parsed: ParsedFile {
                file_id,
                imports: vec![ImportRecord {
                    specifier: spec,
                    names: vec![],
                    default: None,
                    namespace: None,
                    is_type_only: false,
                    is_side_effect: true,
                    span: Span { start: 42, end: 99 },
                }],
                exports: vec![],
                dynamic_imports: vec![DynamicImportRecord {
                    specifier: spec,
                    span: Span {
                        start: 1000,
                        end: u32::MAX,
                    },
                }],
                test_cases: vec![],
            },
        };

        let cached = to_cached(&fact, &interner);
        let mut fresh = Interner::new();
        let restored = from_cached(&cached, &mut fresh);

        assert_eq!(restored.parsed.imports[0].span, Span { start: 42, end: 99 });
        assert_eq!(
            restored.parsed.dynamic_imports[0].span,
            Span {
                start: 1000,
                end: u32::MAX
            }
        );
    }
}
