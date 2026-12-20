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

use soll_core::annotations::{Annotation, Annotations};
use soll_core::category::{DataLanguage, FileCategory, Language};
use soll_core::interner::{InternId, Interner};
use soll_core::path::RootRelativePath;
use soll_core::{ConcurrentInterner, FileId, ModuleSpecifier, Span, SymbolId};
use soll_parser::types::{
    ExportKind, ExportRecord, ExportedName, ImportRecord, ImportedName, ParsedFile,
};
use soll_store::types::{
    CachedAnnotation, CachedDataLanguage, CachedDynamicImportRecord, CachedExportKind,
    CachedExportRecord, CachedExportedName, CachedFileCategory, CachedFileFact, CachedImportRecord,
    CachedImportedName, CachedLanguage, CachedSpan,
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
pub fn to_cached(
    fact: &crate::types::FileFact,
    interner: &Interner,
    collector_fingerprint: &[u8; 8],
) -> CachedFileFact {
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
        dynamic_imports: vec![],
        annotations: fact
            .annotations
            .raw_entries()
            .iter()
            .map(|ann| CachedAnnotation {
                key: ann.key.clone(),
                value: ann.value.clone(),
            })
            .collect(),
        collector_fingerprint: *collector_fingerprint,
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

    // Reconstruct annotations from cached representation by building
    // an Annotations bag from raw Annotation entries. The cached format
    // stores the same key+value bytes as the in-memory Annotation type.
    let annotations = Annotations::from_raw(
        cached
            .annotations
            .iter()
            .map(|ca| Annotation {
                key: ca.key.clone(),
                value: ca.value.clone(),
            })
            .collect(),
    );

    crate::types::FileFact {
        file_id,
        path: rel_path,
        category: convert_category_from_cached(cached.category),
        content_hash: ContentHash(cached.content_hash),
        parsed: ParsedFile {
            file_id,
            imports: {
                let mut imports: Vec<ImportRecord> = cached
                    .imports
                    .iter()
                    .map(|imp| convert_import_from_cached(imp, interner))
                    .collect();
                for di in &cached.dynamic_imports {
                    imports.push(convert_legacy_dynamic_import(di, interner));
                }
                imports
            },
            exports: cached
                .exports
                .iter()
                .map(|exp| convert_export_from_cached(exp, interner))
                .collect(),
            annotations: Annotations::new(),
        },
        annotations,
    }
}

/// Like [`from_cached`], but overrides the path with the provided value.
///
/// Used when retrieving blobs from the content-addressed store where the
/// stored path may be empty or belong to a different file with the same content.
pub fn from_cached_with_path(
    cached: &CachedFileFact,
    path: &str,
    interner: &mut Interner,
) -> crate::types::FileFact {
    let rel_path = RootRelativePath::new(path.to_owned());
    let file_id = FileId::from_root_relative(&rel_path, interner);

    let annotations = Annotations::from_raw(
        cached
            .annotations
            .iter()
            .map(|ca| Annotation {
                key: ca.key.clone(),
                value: ca.value.clone(),
            })
            .collect(),
    );

    crate::types::FileFact {
        file_id,
        path: rel_path,
        category: convert_category_from_cached(cached.category),
        content_hash: crate::types::ContentHash(cached.content_hash),
        parsed: ParsedFile {
            file_id,
            imports: {
                let mut imports: Vec<ImportRecord> = cached
                    .imports
                    .iter()
                    .map(|imp| convert_import_from_cached(imp, interner))
                    .collect();
                for di in &cached.dynamic_imports {
                    imports.push(convert_legacy_dynamic_import(di, interner));
                }
                imports
            },
            exports: cached
                .exports
                .iter()
                .map(|exp| convert_export_from_cached(exp, interner))
                .collect(),
            annotations: Annotations::new(),
        },
        annotations,
    }
}

/// Converts a string-based [`CachedFileFact`] back into an in-memory [`FileFact`],
/// using a pre-populated interner to avoid redundant allocations.
///
/// For each string, calls [`Interner::lookup`] first (O(1), no allocation).
/// Only falls back to [`Interner::intern`] for genuinely new strings that were
/// not present when the interner was loaded from the cache's string table.
/// On a warm cache this eliminates ~520ms of per-string interning overhead
/// compared to [`from_cached`] which always calls `intern`.
///
/// Produces identical output to [`from_cached`] — the only difference is
/// performance when the interner is pre-populated.
pub fn from_cached_with_interner(
    cached: &CachedFileFact,
    interner: &mut Interner,
) -> crate::types::FileFact {
    let path_id = lookup_or_intern(interner, &cached.path);
    let file_id = FileId::new(path_id);
    let rel_path = RootRelativePath::new(cached.path.clone());

    let annotations = Annotations::from_raw(
        cached
            .annotations
            .iter()
            .map(|ca| Annotation {
                key: ca.key.clone(),
                value: ca.value.clone(),
            })
            .collect(),
    );

    crate::types::FileFact {
        file_id,
        path: rel_path,
        category: convert_category_from_cached(cached.category),
        content_hash: crate::types::ContentHash(cached.content_hash),
        parsed: ParsedFile {
            file_id,
            imports: {
                let mut imports: Vec<ImportRecord> = cached
                    .imports
                    .iter()
                    .map(|imp| convert_import_from_cached_with_interner(imp, interner))
                    .collect();
                for di in &cached.dynamic_imports {
                    imports.push(convert_legacy_dynamic_import_with_interner(di, interner));
                }
                imports
            },
            exports: cached
                .exports
                .iter()
                .map(|exp| convert_export_from_cached_with_interner(exp, interner))
                .collect(),
            annotations: Annotations::new(),
        },
        annotations,
    }
}

/// Returns the existing [`InternId`] for `s` if present, otherwise interns it.
///
/// This is the core lookup-or-intern pattern: `lookup` is O(1) with no
/// allocation when the string is already in the interner (the warm-cache
/// fast path), while `intern` handles genuinely new strings.
#[inline]
fn lookup_or_intern(interner: &mut Interner, s: &str) -> InternId {
    match interner.lookup(s) {
        Some(id) => id,
        None => interner.intern(s),
    }
}

/// Like [`from_cached`] but interns into a [`ConcurrentInterner`] for use in
/// the parallel extraction phase.
///
/// The `ConcurrentInterner` provides thread-safe `intern(&self, &str)` so this
/// function can be called from multiple rayon tasks without a mutable borrow.
/// The resulting `FileFact` uses `InternId`s from the concurrent interner's ID
/// space — they will be valid after calling
/// [`ConcurrentInterner::into_interner`].
pub fn from_cached_concurrent(
    cached: &CachedFileFact,
    interner: &ConcurrentInterner,
) -> crate::types::FileFact {
    let path_id = interner.intern(&cached.path);
    let file_id = FileId::new(path_id);
    let rel_path = RootRelativePath::new(cached.path.clone());

    let annotations = Annotations::from_raw(
        cached
            .annotations
            .iter()
            .map(|ca| Annotation {
                key: ca.key.clone(),
                value: ca.value.clone(),
            })
            .collect(),
    );

    crate::types::FileFact {
        file_id,
        path: rel_path,
        category: convert_category_from_cached(cached.category),
        content_hash: crate::types::ContentHash(cached.content_hash),
        parsed: ParsedFile {
            file_id,
            imports: {
                let mut imports: Vec<ImportRecord> = cached
                    .imports
                    .iter()
                    .map(|imp| convert_import_from_cached_concurrent(imp, interner))
                    .collect();
                for di in &cached.dynamic_imports {
                    imports.push(convert_legacy_dynamic_import_concurrent(di, interner));
                }
                imports
            },
            exports: cached
                .exports
                .iter()
                .map(|exp| convert_export_from_cached_concurrent(exp, interner))
                .collect(),
            annotations: Annotations::new(),
        },
        annotations,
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
        Language::Kotlin => CachedLanguage::Kotlin,
        Language::Php => CachedLanguage::Php,
        Language::GitHubActions => CachedLanguage::GitHubActions,
        Language::Python => CachedLanguage::Python,
    }
}

fn convert_language_from_cached(lang: CachedLanguage) -> Language {
    match lang {
        CachedLanguage::TypeScript => Language::TypeScript,
        CachedLanguage::TypeScriptReact => Language::TypeScriptReact,
        CachedLanguage::JavaScript => Language::JavaScript,
        CachedLanguage::JavaScriptReact => Language::JavaScriptReact,
        CachedLanguage::Rust => Language::Rust,
        CachedLanguage::Kotlin => Language::Kotlin,
        CachedLanguage::Php => Language::Php,
        CachedLanguage::GitHubActions => Language::GitHubActions,
        CachedLanguage::Python => Language::Python,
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
        all_specifiers_type: imp.all_specifiers_type,
        is_side_effect: imp.is_side_effect,
        is_dynamic: imp.is_dynamic,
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
        all_specifiers_type: imp.all_specifiers_type,
        is_side_effect: imp.is_side_effect,
        is_dynamic: imp.is_dynamic,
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
        all_specifiers_type: exp.all_specifiers_type,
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
        all_specifiers_type: exp.all_specifiers_type,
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
// Merged import helpers (imports + legacy dynamic_imports)
// ---------------------------------------------------------------------------

/// Converts a legacy `CachedDynamicImportRecord` into an `ImportRecord` with
/// `is_dynamic = true`, using a `&mut Interner` for string interning.
fn convert_legacy_dynamic_import(
    di: &CachedDynamicImportRecord,
    interner: &mut Interner,
) -> ImportRecord {
    ImportRecord {
        all_specifiers_type: false,
        specifier: ModuleSpecifier::new(interner.intern(&di.specifier)),
        names: vec![],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: false,
        is_dynamic: true,
        span: convert_span_from_cached(di.span),
    }
}

/// Converts a legacy `CachedDynamicImportRecord` into an `ImportRecord` with
/// `is_dynamic = true`, using the lookup-or-intern pattern on a pre-populated
/// `Interner`.
fn convert_legacy_dynamic_import_with_interner(
    di: &CachedDynamicImportRecord,
    interner: &mut Interner,
) -> ImportRecord {
    ImportRecord {
        all_specifiers_type: false,
        specifier: ModuleSpecifier::new(lookup_or_intern(interner, &di.specifier)),
        names: vec![],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: false,
        is_dynamic: true,
        span: convert_span_from_cached(di.span),
    }
}

/// Converts a legacy `CachedDynamicImportRecord` into an `ImportRecord` with
/// `is_dynamic = true`, using a `ConcurrentInterner` for thread-safe interning.
fn convert_legacy_dynamic_import_concurrent(
    di: &CachedDynamicImportRecord,
    interner: &ConcurrentInterner,
) -> ImportRecord {
    ImportRecord {
        all_specifiers_type: false,
        specifier: ModuleSpecifier::new(interner.intern(&di.specifier)),
        names: vec![],
        default: None,
        namespace: None,
        is_type_only: false,
        is_side_effect: false,
        is_dynamic: true,
        span: convert_span_from_cached(di.span),
    }
}

// ---------------------------------------------------------------------------
// Lookup-or-intern from_cached helpers (pre-populated Interner)
// ---------------------------------------------------------------------------

/// Converts a [`CachedImportRecord`] into an [`ImportRecord`] using the
/// lookup-or-intern pattern on a pre-populated [`Interner`].
fn convert_import_from_cached_with_interner(
    imp: &CachedImportRecord,
    interner: &mut Interner,
) -> ImportRecord {
    ImportRecord {
        specifier: ModuleSpecifier::new(lookup_or_intern(interner, &imp.specifier)),
        names: imp
            .names
            .iter()
            .map(|n| ImportedName {
                local: SymbolId::new(lookup_or_intern(interner, &n.local)),
                imported: SymbolId::new(lookup_or_intern(interner, &n.imported)),
            })
            .collect(),
        default: imp
            .default
            .as_ref()
            .map(|s| SymbolId::new(lookup_or_intern(interner, s))),
        namespace: imp
            .namespace
            .as_ref()
            .map(|s| SymbolId::new(lookup_or_intern(interner, s))),
        is_type_only: imp.is_type_only,
        all_specifiers_type: imp.all_specifiers_type,
        is_side_effect: imp.is_side_effect,
        is_dynamic: imp.is_dynamic,
        span: convert_span_from_cached(imp.span),
    }
}

/// Converts a [`CachedExportRecord`] into an [`ExportRecord`] using the
/// lookup-or-intern pattern on a pre-populated [`Interner`].
fn convert_export_from_cached_with_interner(
    exp: &CachedExportRecord,
    interner: &mut Interner,
) -> ExportRecord {
    ExportRecord {
        kind: convert_export_kind_from_cached_with_interner(&exp.kind, interner),
        names: exp
            .names
            .iter()
            .map(|n| ExportedName {
                local: SymbolId::new(lookup_or_intern(interner, &n.local)),
                exported: SymbolId::new(lookup_or_intern(interner, &n.exported)),
            })
            .collect(),
        is_type_only: exp.is_type_only,
        all_specifiers_type: exp.all_specifiers_type,
        span: convert_span_from_cached(exp.span),
    }
}

/// Converts a [`CachedExportKind`] into an [`ExportKind`] using the
/// lookup-or-intern pattern on a pre-populated [`Interner`].
fn convert_export_kind_from_cached_with_interner(
    kind: &CachedExportKind,
    interner: &mut Interner,
) -> ExportKind {
    match kind {
        CachedExportKind::Named => ExportKind::Named,
        CachedExportKind::Default => ExportKind::Default,
        CachedExportKind::ReExportNamed { source } => ExportKind::ReExportNamed {
            source: ModuleSpecifier::new(lookup_or_intern(interner, source)),
        },
        CachedExportKind::ReExportWildcard { source } => ExportKind::ReExportWildcard {
            source: ModuleSpecifier::new(lookup_or_intern(interner, source)),
        },
        CachedExportKind::ReExportNamespace { source, namespace } => {
            ExportKind::ReExportNamespace {
                source: ModuleSpecifier::new(lookup_or_intern(interner, source)),
                namespace: SymbolId::new(lookup_or_intern(interner, namespace)),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Concurrent (ConcurrentInterner) from_cached helpers
// ---------------------------------------------------------------------------

/// Converts a [`CachedImportRecord`] into an [`ImportRecord`] using a
/// [`ConcurrentInterner`] for thread-safe interning in the parallel phase.
fn convert_import_from_cached_concurrent(
    imp: &CachedImportRecord,
    interner: &ConcurrentInterner,
) -> ImportRecord {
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
        all_specifiers_type: imp.all_specifiers_type,
        is_side_effect: imp.is_side_effect,
        is_dynamic: imp.is_dynamic,
        span: convert_span_from_cached(imp.span),
    }
}

/// Converts a [`CachedExportRecord`] into an [`ExportRecord`] using a
/// [`ConcurrentInterner`] for thread-safe interning in the parallel phase.
fn convert_export_from_cached_concurrent(
    exp: &CachedExportRecord,
    interner: &ConcurrentInterner,
) -> ExportRecord {
    ExportRecord {
        kind: convert_export_kind_from_cached_concurrent(&exp.kind, interner),
        names: exp
            .names
            .iter()
            .map(|n| ExportedName {
                local: SymbolId::new(interner.intern(&n.local)),
                exported: SymbolId::new(interner.intern(&n.exported)),
            })
            .collect(),
        is_type_only: exp.is_type_only,
        all_specifiers_type: exp.all_specifiers_type,
        span: convert_span_from_cached(exp.span),
    }
}

/// Converts a [`CachedExportKind`] into an [`ExportKind`] using a
/// [`ConcurrentInterner`] for thread-safe interning in the parallel phase.
fn convert_export_kind_from_cached_concurrent(
    kind: &CachedExportKind,
    interner: &ConcurrentInterner,
) -> ExportKind {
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
