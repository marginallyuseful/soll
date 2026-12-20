//! Tests for bidirectional FileFact ↔ CachedFileFact conversion.

mod cache_convert {
    use soll_core::annotations::Annotations;
    use soll_core::category::{DataLanguage, FileCategory, Language};
    use soll_core::interner::Interner;
    use soll_core::path::RootRelativePath;
    use soll_core::{FileId, ModuleSpecifier, Span, SymbolId};
    use soll_facts::cache_convert::{from_cached, to_cached};
    use soll_facts::types::{ContentHash, FileFact};
    use soll_parser::types::{
        ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName, ParsedFile,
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
                        all_specifiers_type: true,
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
                        is_dynamic: false,
                        span: Span { start: 0, end: 50 },
                    },
                    // Default import: import React from "react"
                    ImportRecord {
                        all_specifiers_type: false,
                        specifier: specifier_react,
                        names: vec![],
                        default: Some(sym_react),
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: false,
                        is_dynamic: false,
                        span: Span { start: 51, end: 80 },
                    },
                    // Namespace import: import * as Styles from "./styles"
                    ImportRecord {
                        all_specifiers_type: false,
                        specifier: specifier_styles,
                        names: vec![],
                        default: None,
                        namespace: Some(sym_ns),
                        is_type_only: false,
                        is_side_effect: false,
                        is_dynamic: false,
                        span: Span {
                            start: 81,
                            end: 120,
                        },
                    },
                    // Type-only import: import type { helper } from "./utils"
                    ImportRecord {
                        all_specifiers_type: false,
                        specifier: specifier_utils,
                        names: vec![ImportedName {
                            local: sym_helper,
                            imported: sym_helper,
                        }],
                        default: None,
                        namespace: None,
                        is_type_only: true,
                        is_side_effect: false,
                        is_dynamic: false,
                        span: Span {
                            start: 121,
                            end: 160,
                        },
                    },
                    // Side-effect import: import "./styles"
                    ImportRecord {
                        all_specifiers_type: false,
                        specifier: specifier_styles,
                        names: vec![],
                        default: None,
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: true,
                        is_dynamic: false,
                        span: Span {
                            start: 161,
                            end: 180,
                        },
                    },
                    // Dynamic import: import("./LazyComponent")
                    ImportRecord {
                        all_specifiers_type: false,
                        specifier: specifier_lazy,
                        names: vec![],
                        default: None,
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: false,
                        is_dynamic: true,
                        span: Span {
                            start: 500,
                            end: 540,
                        },
                    },
                ],
                exports: vec![
                    // Named export: export { helper as format }
                    ExportRecord {
                        all_specifiers_type: true,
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
                        all_specifiers_type: false,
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
                        all_specifiers_type: false,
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
                        all_specifiers_type: false,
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
                        all_specifiers_type: false,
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
                        all_specifiers_type: false,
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
                annotations: Annotations::new(),
            },
            annotations: Annotations::new(),
        }
    }

    /// Round-trip: to_cached then from_cached with a fresh interner, verify strings match.
    #[test]
    fn round_trip_rich_fact_preserves_all_strings() {
        let mut orig_interner = Interner::new();
        let original = build_rich_fact(&mut orig_interner);

        let cached = to_cached(&original, &orig_interner, &[0u8; 8]);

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
            assert_eq!(r.all_specifiers_type, o.all_specifiers_type);
            assert_eq!(r.is_side_effect, o.is_side_effect);
            assert_eq!(r.is_dynamic, o.is_dynamic);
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
            assert_eq!(r.all_specifiers_type, o.all_specifiers_type);
            assert_eq!(r.span, o.span);
        }
    }

    /// to_cached produces correct string values in the cached representation.
    #[test]
    fn to_cached_resolves_intern_ids_to_correct_strings() {
        let mut interner = Interner::new();
        let fact = build_rich_fact(&mut interner);
        let cached = to_cached(&fact, &interner, &[0u8; 8]);

        assert_eq!(cached.path, "src/components/Button.tsx");
        assert_eq!(
            cached.content_hash,
            [0xDE, 0xAD, 0xBE, 0xEF, 0xCA, 0xFE, 0xBA, 0xBE]
        );
        assert_eq!(
            cached.category,
            soll_store::types::CachedFileCategory::Source(
                soll_store::types::CachedLanguage::TypeScriptReact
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

        // Dynamic import (now in imports with is_dynamic=true)
        assert_eq!(cached.imports[5].specifier, "./LazyComponent");
        assert!(cached.imports[5].is_dynamic);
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
                annotations: Annotations::new(),
            },
            annotations: Annotations::new(),
        };

        let cached = to_cached(&empty_fact, &interner, &[0u8; 8]);
        assert!(cached.imports.is_empty());
        assert!(cached.exports.is_empty());
        assert_eq!(
            cached.category,
            soll_store::types::CachedFileCategory::Unknown
        );

        let mut fresh = Interner::new();
        let restored = from_cached(&cached, &mut fresh);
        assert_eq!(restored.path.as_str(), "empty.ts");
        assert_eq!(restored.content_hash.0, [0; 8]);
        assert_eq!(restored.category, FileCategory::Unknown);
        assert!(restored.parsed.imports.is_empty());
        assert!(restored.parsed.exports.is_empty());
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
                    annotations: Annotations::new(),
                },
                annotations: Annotations::new(),
            };
            let cached = to_cached(&fact, &interner, &[0u8; 8]);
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
                        all_specifiers_type: false,
                        kind,
                        names: vec![],
                        is_type_only: false,
                        span: Span { start: 0, end: 10 },
                    }],
                    annotations: Annotations::new(),
                },
                annotations: Annotations::new(),
            };

            let cached = to_cached(&fact, &interner, &[0u8; 8]);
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
                imports: vec![
                    ImportRecord {
                        all_specifiers_type: false,
                        specifier: spec,
                        names: vec![],
                        default: None,
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: true,
                        is_dynamic: false,
                        span: Span { start: 42, end: 99 },
                    },
                    ImportRecord {
                        all_specifiers_type: false,
                        specifier: spec,
                        names: vec![],
                        default: None,
                        namespace: None,
                        is_type_only: false,
                        is_side_effect: false,
                        is_dynamic: true,
                        span: Span {
                            start: 1000,
                            end: u32::MAX,
                        },
                    },
                ],
                exports: vec![],
                annotations: Annotations::new(),
            },
            annotations: Annotations::new(),
        };

        let cached = to_cached(&fact, &interner, &[0u8; 8]);
        let mut fresh = Interner::new();
        let restored = from_cached(&cached, &mut fresh);

        assert_eq!(restored.parsed.imports[0].span, Span { start: 42, end: 99 });
        assert!(!restored.parsed.imports[0].is_dynamic);
        assert_eq!(
            restored.parsed.imports[1].span,
            Span {
                start: 1000,
                end: u32::MAX
            }
        );
        assert!(restored.parsed.imports[1].is_dynamic);
    }
}
