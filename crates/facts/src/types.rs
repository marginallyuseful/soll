//! Shared data types for file-level facts.
//!
//! This module defines the three foundational types used throughout the facts
//! pipeline:
//!
//! - [`ContentHash`] — a 64-bit xxHash3 fingerprint used for cache invalidation.
//! - [`FileFact`] — the pure per-file extraction result containing everything
//!   known about a single file without any cross-file resolution.
//! - [`FactsMap`] — a keyed collection of `FileFact`s that forms the primary
//!   input to the reducer pipeline.
//!
//! These types are intentionally data-only: no IO, no parsing, no resolution
//! happens here. Other modules (`extract`, `collection`) build and populate
//! these types; consumers (reducers, graph builders) read from them.

use std::collections::hash_map::Entry;
use std::collections::HashMap;

use soll_core::annotations::Annotations;
use soll_core::category::FileCategory;
use soll_core::path::RootRelativePath;
use soll_core::selector::FactSelector;
use soll_core::FileId;
use soll_parser::types::ParsedFile;

// ---------------------------------------------------------------------------
// ContentHash
// ---------------------------------------------------------------------------

/// A non-cryptographic xxHash3-64 content fingerprint of a source file.
///
/// Why xxHash3-64: it runs at ~20 GB/s on modern hardware — roughly 40x faster
/// than SHA-256 — and its 64-bit output provides collision resistance sufficient
/// for file fingerprinting. A codebase would need ~4 billion files before the
/// birthday-paradox collision probability reaches 50%.
///
/// The hash is stored as 8 raw bytes in little-endian order so it can be
/// compared directly with `==` without deserialisation overhead.
///
/// # Usage
///
/// ```ignore
/// let hash = ContentHash::from_bytes(b"file contents here");
/// println!("{}", hash.to_hex()); // 16-char lowercase hex
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ContentHash(pub [u8; 8]);

impl ContentHash {
    /// Compute a hash from raw bytes using xxHash3-64.
    ///
    /// Converts the 64-bit digest to little-endian byte order so that the
    /// resulting `[u8; 8]` is stable across platforms. Two calls with
    /// identical `data` always produce equal `ContentHash` values.
    pub fn from_bytes(data: &[u8]) -> Self {
        Self(xxhash_rust::xxh3::xxh3_64(data).to_le_bytes())
    }

    /// Render as a 16-character lowercase hex string.
    ///
    /// Produces exactly 16 characters (8 bytes × 2 hex digits per byte).
    /// Lowercase output ensures consistent string comparison with stored cache
    /// keys regardless of how the hex was originally written.
    pub fn to_hex(&self) -> String {
        self.0.iter().map(|b| format!("{:02x}", b)).collect()
    }
}

// ---------------------------------------------------------------------------
// FileFact
// ---------------------------------------------------------------------------

/// Pure per-file extraction result.
///
/// Contains everything known about a single file from static analysis without
/// any cross-file resolution. The `parsed` field holds the raw oxc parser
/// output (imports, exports, test cases); `content_hash` is the xxHash3-64
/// fingerprint used for cache invalidation.
///
/// Why "pure": a `FileFact` is produced from a single file in isolation.
/// Resolution of import specifiers to concrete `FileId`s happens later in the
/// reducer pipeline, after all facts have been extracted.
///
/// Construct via `extract::extract_fact` rather than building directly.
#[derive(Debug)]
pub struct FileFact {
    /// Interned identifier for this file, stable within one analysis run.
    pub file_id: FileId,
    /// Workspace-root-relative path to the file, using forward-slash separators.
    pub path: RootRelativePath,
    /// Broad category of this file (source language, data format, config, etc.).
    pub category: FileCategory,
    /// xxHash3-64 fingerprint of the file's raw bytes.
    ///
    /// Used by the caching layer to detect content changes between runs.
    pub content_hash: ContentHash,
    /// Raw parse result: imports, exports, dynamic imports, and test cases.
    ///
    /// Specifiers in `imports` and `exports` are unresolved at this stage;
    /// the reducer maps them to concrete `FileId`s.
    pub parsed: ParsedFile,
    /// Typed key-value metadata contributed by fact collectors.
    ///
    /// Each collector can write opaque data into this bag during extraction.
    /// The annotations survive caching and are available to reducers and
    /// graph consumers.
    pub annotations: Annotations,
}

// ---------------------------------------------------------------------------
// FactsMap
// ---------------------------------------------------------------------------

/// Collection of `FileFact`s keyed by `FileId`.
///
/// The primary input to the reducer pipeline. After all files have been
/// extracted in parallel (via `collection::collect_facts`), the results are
/// merged into a single `FactsMap` that reducers can query by `FileId` or
/// iterate in full.
///
/// Backed by a `Vec` in insertion order, with a `HashMap` of positions for
/// O(1) lookup. The map owns its facts; consumers that need temporary subsets
/// can use `select` to borrow slices.
#[derive(Debug, Default)]
pub struct FactsMap {
    /// Internal storage: each `FileId` has exactly one `FileFact`.
    ///
    /// Duplicate inserts for the same `FileId` overwrite the previous entry,
    /// which allows incremental updates to refresh stale facts.
    facts: Vec<FileFact>,
    positions: HashMap<FileId, usize>,
}

impl FactsMap {
    /// Creates an empty `FactsMap` with no facts.
    ///
    /// Equivalent to `FactsMap::default()`. Prefer this constructor when
    /// building a map programmatically to signal intent clearly.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert a `FileFact`, keyed by its `file_id`.
    ///
    /// If a fact with the same `file_id` already exists, it is replaced.
    /// This is intentional: incremental extraction re-extracts only changed
    /// files and calls `insert` to overwrite stale entries.
    pub fn insert(&mut self, fact: FileFact) {
        match self.positions.entry(fact.file_id) {
            Entry::Occupied(position) => self.facts[*position.get()] = fact,
            Entry::Vacant(position) => {
                position.insert(self.facts.len());
                self.facts.push(fact);
            }
        }
    }

    /// Returns a reference to the fact for `file_id`, or `None` if absent.
    ///
    /// O(1) lookup via the underlying `HashMap`. Returns `None` for any
    /// `FileId` that has not been inserted, rather than panicking.
    pub fn get(&self, file_id: FileId) -> Option<&FileFact> {
        self.positions
            .get(&file_id)
            .map(|&position| &self.facts[position])
    }

    /// Iterates over all `(FileId, FileFact)` pairs in insertion order.
    ///
    /// Use this when you need to process every fact — for example when
    /// building the import graph from scratch. For filtered views, prefer
    /// `select` to avoid allocating a Vec for the full set.
    pub fn iter(&self) -> impl Iterator<Item = (&FileId, &FileFact)> {
        self.facts.iter().map(|fact| (&fact.file_id, fact))
    }

    /// Returns the number of facts in the map.
    ///
    /// Reflects the current count of distinct `FileId` entries; duplicate
    /// inserts do not increase the count.
    pub fn len(&self) -> usize {
        self.facts.len()
    }

    /// Returns `true` if the map contains no facts.
    ///
    /// Equivalent to `self.len() == 0`. Provided for idiomatic Rust usage
    /// and to satisfy `clippy::len_without_is_empty`.
    pub fn is_empty(&self) -> bool {
        self.facts.is_empty()
    }

    /// Returns all facts whose `category` satisfies `selector`.
    ///
    /// Filters in a single pass over the map and collects matching references
    /// into a `Vec`. The results keep the insertion order.
    ///
    /// # Example
    ///
    /// ```ignore
    /// let ts_only = FactSelector::new()
    ///     .with_languages(vec![Language::TypeScript]);
    /// let ts_facts = facts_map.select(&ts_only);
    /// ```
    pub fn select(&self, selector: &FactSelector) -> Vec<&FileFact> {
        self.facts
            .iter()
            .filter(|fact| selector.matches(fact.category))
            .collect()
    }
}
