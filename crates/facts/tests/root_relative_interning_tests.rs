//! Tests that facts collection and cache deserialization produce consistent FileIds.
//!
//! The key invariant: a file parsed fresh and a file loaded from cache must
//! produce the same `FileId`, because both should intern the root-relative path.

use filescope_core::annotations::Annotations;
use filescope_core::ids::FileId;
use filescope_core::interner::Interner;
use filescope_core::path::RootRelativePath;
use filescope_facts::cache_convert::{from_cached, to_cached};
use filescope_facts::types::{ContentHash, FileFact};
use filescope_parser::types::ParsedFile;
use filescope_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};

/// Helper to create a minimal FileFact for testing.
fn make_file_fact(interner: &mut Interner, rel_path: &str) -> FileFact {
    let path = RootRelativePath::new(rel_path);
    let file_id = FileId::from_root_relative(&path, interner);
    FileFact {
        file_id,
        path,
        category: filescope_core::category::FileCategory::Source(
            filescope_core::category::Language::TypeScript,
        ),
        content_hash: ContentHash([0u8; 8]),
        parsed: ParsedFile {
            file_id,
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            annotations: Annotations::new(),
        },
        annotations: Annotations::new(),
    }
}

#[test]
fn cache_round_trip_preserves_file_id() {
    let mut interner = Interner::new();
    let fact = make_file_fact(&mut interner, "src/app.ts");
    let original_id = fact.file_id;

    // Serialize to cache format
    let cached = to_cached(&fact, &interner, &[0u8; 8]);

    // Deserialize into a fresh interner (simulates a new run)
    let mut fresh_interner = Interner::new();
    let restored = from_cached(&cached, &mut fresh_interner);

    // The FileId values differ numerically (different interners), but
    // they must resolve to the same string
    assert_eq!(
        original_id.resolve(&interner),
        restored.file_id.resolve(&fresh_interner),
        "Round-tripped FileId must resolve to the same root-relative path"
    );
}

#[test]
fn cache_round_trip_file_id_resolves_to_root_relative() {
    let mut interner = Interner::new();
    let fact = make_file_fact(&mut interner, "packages/utils/src/helpers.ts");

    let cached = to_cached(&fact, &interner, &[0u8; 8]);
    let mut fresh_interner = Interner::new();
    let restored = from_cached(&cached, &mut fresh_interner);

    let resolved = restored.file_id.resolve(&fresh_interner);
    assert!(
        !resolved.starts_with('/'),
        "Cached FileId must resolve to root-relative path, got: {resolved}"
    );
    assert_eq!(resolved, "packages/utils/src/helpers.ts");
}

#[test]
fn from_cached_file_id_matches_from_root_relative() {
    let mut interner = Interner::new();
    let cached = CachedFileFact {
        path: "src/index.ts".to_string(),
        content_hash: [0u8; 8],
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0u8; 8],
    };

    let restored = from_cached(&cached, &mut interner);

    // The FileId from cache should be the same as one created via from_root_relative
    let path = RootRelativePath::new("src/index.ts");
    let canonical_id = FileId::from_root_relative(&path, &mut interner);

    assert_eq!(
        restored.file_id, canonical_id,
        "FileId from cache must equal FileId from from_root_relative for the same path"
    );
}
