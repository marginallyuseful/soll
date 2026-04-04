//! Bidirectional conversion between interner-based facts and string-based cached facts.
//!
//! The pipeline stores per-file facts in two representations:
//!
//! - **In-memory** (`FileFact`, `ParsedFile`, etc.) — uses interned `InternId`s for
//!   zero-cost equality and compact storage within a single analysis run.
//! - **On-disk** (`CachedFileFact`, etc.) — uses owned `String` fields so the cache
//!   is self-contained and readable without the original interner.
//!
//! This module bridges the two, converting in both directions:
//!
//! - [`to_cached`] — resolves all `InternId`s to strings for serialisation.
//! - [`from_cached`] — interns all strings back into a (possibly fresh) interner.

use filescope_core::category::{DataLanguage, FileCategory, Language};
use filescope_core::interner::Interner;
use filescope_core::path::RootRelativePath;
use filescope_core::{FileId, ModuleSpecifier, Span, SymbolId};
use filescope_parser::types::{
    DynamicImportRecord, ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName,
    ParsedFile, TestCaseKind, TestCaseRecord,
};
use filescope_store::types::{
    CachedDataLanguage, CachedDynamicImportRecord, CachedExportKind, CachedExportRecord,
    CachedExportedName, CachedFileCategory, CachedFileFact, CachedImportRecord, CachedImportedName,
    CachedLanguage, CachedSpan, CachedTestCaseKind, CachedTestCaseRecord,
};

use crate::types::ContentHash;

/// Converts an in-memory [`FileFact`] to a string-based [`CachedFileFact`] for serialisation.
///
/// Every `InternId` inside the fact is resolved to its string representation via the
/// provided `interner`. The resulting `CachedFileFact` is fully self-contained and can
/// be serialised without access to the interner.
///
/// # Panics
///
/// Panics if any `InternId` in `fact` was not produced by `interner`.
pub fn to_cached(fact: &crate::types::FileFact, interner: &Interner) -> CachedFileFact {
    CachedFileFact {
        path: fact.path.as_str().to_owned(),
        content_hash: fact.content_hash.0,
        category: convert_category_to_cached(fact.category),
        imports: fact
            .parsed
            .imports
            .iter()
            .map(|imp| convert_import_to_cached(imp, interner))
            .collect(),
        exports: fact
            .parsed
            .exports
            .iter()
            .map(|exp| convert_export_to_cached(exp, interner))
            .collect(),
        dynamic_imports: fact
            .parsed
            .dynamic_imports
            .iter()
            .map(|di| convert_dynamic_import_to_cached(di, interner))
            .collect(),
        test_cases: fact
            .parsed
            .test_cases
            .iter()
            .map(|tc| convert_test_case_to_cached(tc, interner))
            .collect(),
    }
}

/// Converts a string-based [`CachedFileFact`] back into an in-memory [`FileFact`],
/// interning all strings into the provided `interner`.
///
/// The `interner` is mutated to add any strings not already present. This allows
/// round-tripping through the cache with a fresh interner — the new `InternId`s may
/// differ numerically from the originals, but they will resolve to the same strings.
pub fn from_cached(cached: &CachedFileFact, interner: &mut Interner) -> crate::types::FileFact {
    let rel_path = RootRelativePath::new(cached.path.clone());
    let file_id = FileId::from_root_relative(&rel_path, interner);

    crate::types::FileFact {
        file_id,
        path: rel_path,
        category: convert_category_from_cached(cached.category),
        content_hash: ContentHash(cached.content_hash),
        parsed: ParsedFile {
            file_id,
            imports: cached
                .imports
                .iter()
                .map(|imp| convert_import_from_cached(imp, interner))
                .collect(),
            exports: cached
                .exports
                .iter()
                .map(|exp| convert_export_from_cached(exp, interner))
                .collect(),
            dynamic_imports: cached
                .dynamic_imports
                .iter()
                .map(|di| convert_dynamic_import_from_cached(di, interner))
                .collect(),
            test_cases: cached
                .test_cases
                .iter()
                .map(|tc| convert_test_case_from_cached(tc, interner))
                .collect(),
        },
    }
}

// ---------------------------------------------------------------------------
// Category conversions
// ---------------------------------------------------------------------------

fn convert_category_to_cached(cat: FileCategory) -> CachedFileCategory {
    match cat {
        FileCategory::Source(lang) => CachedFileCategory::Source(convert_language_to_cached(lang)),
        FileCategory::Data(data) => CachedFileCategory::Data(convert_data_language_to_cached(data)),
        FileCategory::Config => CachedFileCategory::Config,
        FileCategory::Unknown => CachedFileCategory::Unknown,
    }
}

fn convert_category_from_cached(cat: CachedFileCategory) -> FileCategory {
    match cat {
        CachedFileCategory::Source(lang) => {
            FileCategory::Source(convert_language_from_cached(lang))
        }
        CachedFileCategory::Data(data) => {
            FileCategory::Data(convert_data_language_from_cached(data))
        }
        CachedFileCategory::Config => FileCategory::Config,
        CachedFileCategory::Unknown => FileCategory::Unknown,
    }
}

fn convert_language_to_cached(lang: Language) -> CachedLanguage {
    match lang {
        Language::TypeScript => CachedLanguage::TypeScript,
        Language::TypeScriptReact => CachedLanguage::TypeScriptReact,
        Language::JavaScript => CachedLanguage::JavaScript,
        Language::JavaScriptReact => CachedLanguage::JavaScriptReact,
        Language::Rust => CachedLanguage::Rust,
    }
}

fn convert_language_from_cached(lang: CachedLanguage) -> Language {
    match lang {
        CachedLanguage::TypeScript => Language::TypeScript,
        CachedLanguage::TypeScriptReact => Language::TypeScriptReact,
        CachedLanguage::JavaScript => Language::JavaScript,
        CachedLanguage::JavaScriptReact => Language::JavaScriptReact,
        CachedLanguage::Rust => Language::Rust,
    }
}

fn convert_data_language_to_cached(data: DataLanguage) -> CachedDataLanguage {
    match data {
        DataLanguage::Json => CachedDataLanguage::Json,
        DataLanguage::Yaml => CachedDataLanguage::Yaml,
        DataLanguage::Toml => CachedDataLanguage::Toml,
    }
}

fn convert_data_language_from_cached(data: CachedDataLanguage) -> DataLanguage {
    match data {
        CachedDataLanguage::Json => DataLanguage::Json,
        CachedDataLanguage::Yaml => DataLanguage::Yaml,
        CachedDataLanguage::Toml => DataLanguage::Toml,
    }
}

// ---------------------------------------------------------------------------
// Span conversions
// ---------------------------------------------------------------------------

fn convert_span_to_cached(span: Span) -> CachedSpan {
    CachedSpan {
        start: span.start,
        end: span.end,
    }
}

fn convert_span_from_cached(span: CachedSpan) -> Span {
    Span {
        start: span.start,
        end: span.end,
    }
}

// ---------------------------------------------------------------------------
// Import conversions
// ---------------------------------------------------------------------------

fn convert_import_to_cached(imp: &ImportRecord, interner: &Interner) -> CachedImportRecord {
    CachedImportRecord {
        specifier: interner.resolve(imp.specifier.0).to_owned(),
        names: imp
            .names
            .iter()
            .map(|n| CachedImportedName {
                local: interner.resolve(n.local.0).to_owned(),
                imported: interner.resolve(n.imported.0).to_owned(),
            })
            .collect(),
        default: imp.default.map(|s| interner.resolve(s.0).to_owned()),
        namespace: imp.namespace.map(|s| interner.resolve(s.0).to_owned()),
        is_type_only: imp.is_type_only,
        is_side_effect: imp.is_side_effect,
        span: convert_span_to_cached(imp.span),
    }
}

fn convert_import_from_cached(imp: &CachedImportRecord, interner: &mut Interner) -> ImportRecord {
    ImportRecord {
        specifier: ModuleSpecifier::new(interner.intern(&imp.specifier)),
        names: imp
            .names
            .iter()
            .map(|n| ImportedName {
                local: SymbolId::new(interner.intern(&n.local)),
                imported: SymbolId::new(interner.intern(&n.imported)),
            })
            .collect(),
        default: imp
            .default
            .as_ref()
            .map(|s| SymbolId::new(interner.intern(s))),
        namespace: imp
            .namespace
            .as_ref()
            .map(|s| SymbolId::new(interner.intern(s))),
        is_type_only: imp.is_type_only,
        is_side_effect: imp.is_side_effect,
        span: convert_span_from_cached(imp.span),
    }
}

// ---------------------------------------------------------------------------
// Export conversions
// ---------------------------------------------------------------------------

fn convert_export_to_cached(exp: &ExportRecord, interner: &Interner) -> CachedExportRecord {
    CachedExportRecord {
        kind: convert_export_kind_to_cached(&exp.kind, interner),
        names: exp
            .names
            .iter()
            .map(|n| CachedExportedName {
                local: interner.resolve(n.local.0).to_owned(),
                exported: interner.resolve(n.exported.0).to_owned(),
            })
            .collect(),
        is_type_only: exp.is_type_only,
        span: convert_span_to_cached(exp.span),
    }
}

fn convert_export_kind_to_cached(kind: &ExportKind, interner: &Interner) -> CachedExportKind {
    match kind {
        ExportKind::Named => CachedExportKind::Named,
        ExportKind::Default => CachedExportKind::Default,
        ExportKind::ReExportNamed { source } => CachedExportKind::ReExportNamed {
            source: interner.resolve(source.0).to_owned(),
        },
        ExportKind::ReExportWildcard { source } => CachedExportKind::ReExportWildcard {
            source: interner.resolve(source.0).to_owned(),
        },
        ExportKind::ReExportNamespace { source, namespace } => {
            CachedExportKind::ReExportNamespace {
                source: interner.resolve(source.0).to_owned(),
                namespace: interner.resolve(namespace.0).to_owned(),
            }
        }
    }
}

fn convert_export_from_cached(exp: &CachedExportRecord, interner: &mut Interner) -> ExportRecord {
    ExportRecord {
        kind: convert_export_kind_from_cached(&exp.kind, interner),
        names: exp
            .names
            .iter()
            .map(|n| ExportedName {
                local: SymbolId::new(interner.intern(&n.local)),
                exported: SymbolId::new(interner.intern(&n.exported)),
            })
            .collect(),
        is_type_only: exp.is_type_only,
        span: convert_span_from_cached(exp.span),
    }
}

fn convert_export_kind_from_cached(kind: &CachedExportKind, interner: &mut Interner) -> ExportKind {
    match kind {
        CachedExportKind::Named => ExportKind::Named,
        CachedExportKind::Default => ExportKind::Default,
        CachedExportKind::ReExportNamed { source } => ExportKind::ReExportNamed {
            source: ModuleSpecifier::new(interner.intern(source)),
        },
        CachedExportKind::ReExportWildcard { source } => ExportKind::ReExportWildcard {
            source: ModuleSpecifier::new(interner.intern(source)),
        },
        CachedExportKind::ReExportNamespace { source, namespace } => {
            ExportKind::ReExportNamespace {
                source: ModuleSpecifier::new(interner.intern(source)),
                namespace: SymbolId::new(interner.intern(namespace)),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Dynamic import conversions
// ---------------------------------------------------------------------------

fn convert_dynamic_import_to_cached(
    di: &DynamicImportRecord,
    interner: &Interner,
) -> CachedDynamicImportRecord {
    CachedDynamicImportRecord {
        specifier: interner.resolve(di.specifier.0).to_owned(),
        span: convert_span_to_cached(di.span),
    }
}

fn convert_dynamic_import_from_cached(
    di: &CachedDynamicImportRecord,
    interner: &mut Interner,
) -> DynamicImportRecord {
    DynamicImportRecord {
        specifier: ModuleSpecifier::new(interner.intern(&di.specifier)),
        span: convert_span_from_cached(di.span),
    }
}

// ---------------------------------------------------------------------------
// Test case conversions
// ---------------------------------------------------------------------------

fn convert_test_case_to_cached(tc: &TestCaseRecord, interner: &Interner) -> CachedTestCaseRecord {
    CachedTestCaseRecord {
        kind: match tc.kind {
            TestCaseKind::Describe => CachedTestCaseKind::Describe,
            TestCaseKind::It => CachedTestCaseKind::It,
            TestCaseKind::Test => CachedTestCaseKind::Test,
        },
        name: tc.name.clone(),
        symbols_used: tc
            .symbols_used
            .iter()
            .map(|s| interner.resolve(s.0).to_owned())
            .collect(),
        span: convert_span_to_cached(tc.span),
    }
}

fn convert_test_case_from_cached(
    tc: &CachedTestCaseRecord,
    interner: &mut Interner,
) -> TestCaseRecord {
    TestCaseRecord {
        kind: match tc.kind {
            CachedTestCaseKind::Describe => TestCaseKind::Describe,
            CachedTestCaseKind::It => TestCaseKind::It,
            CachedTestCaseKind::Test => TestCaseKind::Test,
        },
        name: tc.name.clone(),
        symbols_used: tc
            .symbols_used
            .iter()
            .map(|s| SymbolId::new(interner.intern(s)))
            .collect(),
        span: convert_span_from_cached(tc.span),
    }
}
