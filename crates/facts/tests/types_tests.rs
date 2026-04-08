//! Tests for `FileFact`, `ContentHash`, and `FactsMap` defined in
//! `crates/facts/src/types.rs`.
//!
//! These tests exercise the FACT-002 contract: correct xxHash3-64 hashing,
//! determinism, hex formatting, and FactsMap CRUD / select behaviour.

use filescope_core::annotations::Annotations;
use filescope_core::category::{FileCategory, Language};
use filescope_core::ids::FileId;
use filescope_core::interner::InternId;
use filescope_core::path::RootRelativePath;
use filescope_core::selector::FactSelector;
use filescope_facts::types::{ContentHash, FactsMap, FileFact};
use filescope_parser::types::ParsedFile;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Build a minimal `FileId` without a real interner — used only for key
/// equality inside tests, not resolved back to a string.
fn file_id(n: u32) -> FileId {
    FileId::new(InternId(n))
}

/// Construct a minimal `ParsedFile` with no imports or exports.
///
/// Tests that need a `FileFact` can call this to avoid pulling in the
/// full parsing pipeline.
fn empty_parsed_file(id: FileId) -> ParsedFile {
    ParsedFile {
        file_id: id,
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: Annotations::new(),
    }
}

/// Build a `FileFact` with a TypeScript source category.
fn make_ts_fact(n: u32) -> FileFact {
    let id = file_id(n);
    FileFact {
        file_id: id,
        path: RootRelativePath::new(format!("src/file{}.ts", n)),
        category: FileCategory::Source(Language::TypeScript),
        content_hash: ContentHash::from_bytes(format!("content{}", n).as_bytes()),
        parsed: empty_parsed_file(id),
        annotations: Annotations::new(),
    }
}

/// Build a `FileFact` with a Rust source category.
fn make_rs_fact(n: u32) -> FileFact {
    let id = file_id(n);
    FileFact {
        file_id: id,
        path: RootRelativePath::new(format!("src/file{}.rs", n)),
        category: FileCategory::Source(Language::Rust),
        content_hash: ContentHash::from_bytes(format!("content{}", n).as_bytes()),
        parsed: empty_parsed_file(id),
        annotations: Annotations::new(),
    }
}

// ---------------------------------------------------------------------------
// ContentHash — correctness
// ---------------------------------------------------------------------------

/// Verifies that `ContentHash::from_bytes` computes the expected xxHash3-64
/// value for a known input and stores it in little-endian byte order.
#[test]
fn facts_types_content_hash_from_bytes_known_value() {
    let data = b"hello, world!";
    let hash = ContentHash::from_bytes(data);
    let expected = xxhash_rust::xxh3::xxh3_64(data).to_le_bytes();
    assert_eq!(hash.0, expected, "ContentHash bytes must match xxh3_64 LE");
    assert_ne!(
        hash.0, [0u8; 8],
        "hash should be non-zero for non-empty input"
    );
}

/// Ensures the hash function is deterministic: identical byte slices must
/// always produce equal `ContentHash` values regardless of call order.
#[test]
fn facts_types_content_hash_deterministic() {
    let h1 = ContentHash::from_bytes(b"determinism");
    let h2 = ContentHash::from_bytes(b"determinism");
    assert_eq!(h1, h2);
}

/// Verifies `to_hex` produces a lowercase 16-character hex string.
///
/// 8 bytes × 2 hex chars per byte = 16 chars. Uppercase chars would break
/// comparison with stored hex keys.
#[test]
fn facts_types_content_hash_to_hex_format() {
    let hash = ContentHash::from_bytes(b"hex test");
    let hex = hash.to_hex();
    assert_eq!(
        hex.len(),
        16,
        "hex string must be 16 characters (8 bytes × 2)"
    );
    assert!(
        hex.chars()
            .all(|c: char| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        "hex string must be lowercase: got {hex}"
    );
}

/// Confirms that two distinct inputs never produce the same `ContentHash`.
///
/// While hash collisions are theoretically possible, they are astronomically
/// unlikely for inputs this short; a collision here would indicate a bug.
#[test]
fn facts_types_content_hash_different_inputs_differ() {
    let h_foo = ContentHash::from_bytes(b"foo");
    let h_bar = ContentHash::from_bytes(b"bar");
    assert_ne!(h_foo, h_bar);
}

// ---------------------------------------------------------------------------
// FactsMap — construction and mutation
// ---------------------------------------------------------------------------

/// A freshly constructed `FactsMap` must report zero length and be empty.
#[test]
fn facts_types_facts_map_new_is_empty() {
    let map = FactsMap::new();
    assert!(map.is_empty());
    assert_eq!(map.len(), 0);
}

/// After inserting a `FileFact`, `get` must return that exact fact by `FileId`.
#[test]
fn facts_types_facts_map_insert_and_get_roundtrip() {
    let mut map = FactsMap::new();
    let fact = make_ts_fact(0);
    let id = fact.file_id;
    map.insert(fact);
    let retrieved = map.get(id).expect("fact should be present after insert");
    assert_eq!(retrieved.file_id, id);
}

/// `len` must reflect the exact number of inserted facts, and `is_empty`
/// must return `false` once at least one fact has been inserted.
#[test]
fn facts_types_facts_map_len_and_is_empty() {
    let mut map = FactsMap::new();
    assert!(map.is_empty());
    map.insert(make_ts_fact(1));
    assert!(!map.is_empty());
    assert_eq!(map.len(), 1);
    map.insert(make_ts_fact(2));
    assert_eq!(map.len(), 2);
}

/// `get` must return `None` for a `FileId` that was never inserted.
#[test]
fn facts_types_facts_map_get_missing_returns_none() {
    let map = FactsMap::new();
    assert!(map.get(file_id(99)).is_none());
}

/// `iter` must yield exactly the same number of entries as were inserted,
/// with no duplicates and no missing items.
#[test]
fn facts_types_facts_map_iter_yields_all_facts() {
    let mut map = FactsMap::new();
    map.insert(make_ts_fact(10));
    map.insert(make_ts_fact(11));
    map.insert(make_ts_fact(12));
    let collected: Vec<_> = map.iter().collect();
    assert_eq!(collected.len(), 3);
}

// ---------------------------------------------------------------------------
// FactsMap::select
// ---------------------------------------------------------------------------

/// A default `FactSelector` (no filters) must return all inserted facts.
#[test]
fn facts_types_facts_map_select_default_returns_all() {
    let mut map = FactsMap::new();
    map.insert(make_ts_fact(20));
    map.insert(make_rs_fact(21));
    let selector = FactSelector::new();
    let results = map.select(&selector);
    assert_eq!(results.len(), 2, "default selector must return all facts");
}

/// A language-filtered `FactSelector` must return only facts whose category
/// matches the requested language, excluding all others.
#[test]
fn facts_types_facts_map_select_language_filter_returns_matching_only() {
    let mut map = FactsMap::new();
    map.insert(make_ts_fact(30));
    map.insert(make_ts_fact(31));
    map.insert(make_rs_fact(32));

    let selector = FactSelector::new().with_languages(vec![Language::TypeScript]);
    let results = map.select(&selector);
    assert_eq!(results.len(), 2, "only TypeScript facts should be returned");
    for fact in &results {
        assert_eq!(
            fact.category,
            FileCategory::Source(Language::TypeScript),
            "every selected fact must be TypeScript"
        );
    }
}

/// Selecting with a language that has no matching facts returns an empty vec,
/// not a panic or partial result.
#[test]
fn facts_types_facts_map_select_no_match_returns_empty() {
    let mut map = FactsMap::new();
    map.insert(make_ts_fact(40));
    let selector = FactSelector::new().with_languages(vec![Language::Rust]);
    assert!(map.select(&selector).is_empty());
}
