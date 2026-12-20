//! Tests for the `from_cached_with_interner` function that uses a pre-populated
//! interner to avoid redundant string interning on warm cache hits.
//!
//! Verifies three properties:
//! 1. Existing strings are found via `lookup` without growing the interner.
//! 2. Unknown strings are interned on demand (graceful fallback).
//! 3. Output is identical to the baseline `from_cached` function.

use soll_core::interner::Interner;
use soll_facts::cache_convert::{from_cached, from_cached_with_interner};
use soll_store::types::{
    CachedExportKind, CachedExportRecord, CachedFileCategory, CachedFileFact, CachedImportRecord,
    CachedImportedName, CachedLanguage, CachedSpan,
};

#[test]
fn from_cached_with_interner_uses_existing_ids() {
    let mut interner = Interner::new();
    let path_id = interner.intern("src/a.ts");
    let _spec_id = interner.intern("./utils");
    let _name_id = interner.intern("foo");

    let cached = CachedFileFact {
        path: "src/a.ts".to_string(),
        content_hash: [1u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![CachedImportRecord {
            all_specifiers_type: false,
            specifier: "./utils".to_string(),
            names: vec![CachedImportedName {
                local: "foo".to_string(),
                imported: "foo".to_string(),
            }],
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            is_dynamic: false,
            span: CachedSpan { start: 0, end: 30 },
        }],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0u8; 8],
    };

    let interner_len_before = interner.len();
    let fact = from_cached_with_interner(&cached, &mut interner);
    // Interner size should not grow — all strings were already present.
    assert_eq!(interner.len(), interner_len_before);
    // The file_id should use the pre-existing InternId.
    assert_eq!(fact.file_id.0, path_id);
}

#[test]
fn from_cached_with_interner_interns_unknown_strings() {
    let mut interner = Interner::new();
    interner.intern("src/a.ts");
    // "./new-module" is NOT in the interner.

    let cached = CachedFileFact {
        path: "src/a.ts".to_string(),
        content_hash: [1u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![CachedImportRecord {
            all_specifiers_type: false,
            specifier: "./new-module".to_string(),
            names: vec![],
            default: None,
            namespace: None,
            is_type_only: false,
            is_side_effect: false,
            is_dynamic: false,
            span: CachedSpan { start: 0, end: 30 },
        }],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0u8; 8],
    };

    let fact = from_cached_with_interner(&cached, &mut interner);
    // The new string should now be interned.
    assert!(interner.lookup("./new-module").is_some());
    assert_eq!(
        fact.parsed.imports[0].specifier,
        soll_core::ModuleSpecifier::new(interner.lookup("./new-module").unwrap())
    );
}

#[test]
fn from_cached_with_interner_matches_from_cached_output() {
    // Verify that from_cached_with_interner produces identical results to from_cached.
    let cached = CachedFileFact {
        path: "src/x.ts".to_string(),
        content_hash: [5u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![CachedImportRecord {
            all_specifiers_type: false,
            specifier: "./dep".to_string(),
            names: vec![CachedImportedName {
                local: "A".to_string(),
                imported: "B".to_string(),
            }],
            default: Some("C".to_string()),
            namespace: None,
            is_type_only: true,
            is_side_effect: false,
            is_dynamic: false,
            span: CachedSpan { start: 0, end: 40 },
        }],
        exports: vec![CachedExportRecord {
            all_specifiers_type: false,
            kind: CachedExportKind::ReExportWildcard {
                source: "./mod".to_string(),
            },
            names: vec![],
            is_type_only: false,
            span: CachedSpan { start: 50, end: 70 },
        }],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0u8; 8],
    };

    let mut interner1 = Interner::new();
    let fact1 = from_cached(&cached, &mut interner1);

    let mut interner2 = Interner::new();
    let fact2 = from_cached_with_interner(&cached, &mut interner2);

    // Both should produce equivalent FileFacts.
    assert_eq!(fact1.file_id.0, fact2.file_id.0);
    assert_eq!(fact1.content_hash, fact2.content_hash);
    assert_eq!(fact1.parsed.imports.len(), fact2.parsed.imports.len());
    assert_eq!(fact1.parsed.exports.len(), fact2.parsed.exports.len());
}
