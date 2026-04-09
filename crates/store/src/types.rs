//! Cached fact types that are serialized to and from the persistent cache.
//!
//! Every type in this module is designed for compact binary serialization via
//! `postcard`. The types mirror the in-memory fact structures from `filescope-core`
//! but use owned `String` fields instead of interned identifiers, because the
//! cache must be readable without access to the original string interner.

use serde::{Deserialize, Serialize};

/// Schema version for the cache format.
///
/// Bump this whenever the serialized layout changes in a backwards-incompatible
/// way. Readers must reject data whose version does not match.
pub const CACHE_SCHEMA_VERSION: u32 = 1;

/// A single key-value annotation entry in the cached format.
///
/// Stores the annotation key and its raw postcard-serialized value bytes.
/// This is the cache representation of [`filescope_core::annotations::Annotation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedAnnotation {
    /// Human-readable identifier for this annotation.
    pub key: String,
    /// Postcard-serialized value bytes.
    pub value: Vec<u8>,
}

/// A fully parsed set of facts about a single source file, ready for caching.
///
/// This is the top-level unit of cache storage: one `CachedFileFact` per file.
/// It captures everything the graph builder needs to reconstruct edges and
/// affected sets without re-parsing the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedFileFact {
    /// Workspace-relative path of the source file.
    pub path: String,
    /// 8-byte content hash (e.g. xxHash64) used to detect staleness.
    pub content_hash: [u8; 8],
    /// What kind of file this is (source language, data format, config, etc.).
    pub category: CachedFileCategory,
    /// Static import statements found in the file.
    pub imports: Vec<CachedImportRecord>,
    /// Export declarations found in the file.
    pub exports: Vec<CachedExportRecord>,
    /// Dynamic `import()` expressions found in the file.
    pub dynamic_imports: Vec<CachedDynamicImportRecord>,
    /// Collector-contributed annotations in cached format.
    ///
    /// Each entry stores the raw postcard-serialized bytes from the
    /// original [`Annotations`] bag. The cache layer round-trips these
    /// without interpreting the values.
    #[serde(default)]
    pub annotations: Vec<CachedAnnotation>,
    /// xxHash3-64 fingerprint of the active collector set at write time.
    ///
    /// When reading from cache, the pipeline compares this fingerprint
    /// against the current registry's fingerprint. A mismatch means
    /// the cached fact may be missing annotations from a newly-enabled
    /// collector, so the cache entry is rejected.
    #[serde(default)]
    pub collector_fingerprint: [u8; 8],
}

/// A single static import statement.
///
/// Captures both the specifier (the string passed to `import`/`require`) and
/// the individual names that are imported, along with metadata like whether
/// the import is type-only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedImportRecord {
    /// The module specifier string (e.g. `"./foo"`, `"react"`).
    pub specifier: String,
    /// Named imports: `import { a as b } from "..."` produces `CachedImportedName { local: "b", imported: "a" }`.
    pub names: Vec<CachedImportedName>,
    /// The local binding for a default import, if present.
    pub default: Option<String>,
    /// The local binding for a namespace import (`import * as ns`), if present.
    pub namespace: Option<String>,
    /// Whether this import is `import type { ... }`.
    pub is_type_only: bool,
    /// Whether this import has no bindings (`import "./side-effect"`).
    pub is_side_effect: bool,
    /// Source span of the import statement.
    pub span: CachedSpan,
}

/// A single export declaration.
///
/// Covers named exports, default exports, and all flavours of re-exports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedExportRecord {
    /// What flavour of export this is (named, default, re-export, etc.).
    pub kind: CachedExportKind,
    /// The individual names being exported.
    pub names: Vec<CachedExportedName>,
    /// Whether this export is `export type { ... }`.
    pub is_type_only: bool,
    /// Source span of the export declaration.
    pub span: CachedSpan,
}

/// Discriminant for the different kinds of export.
///
/// Re-export variants carry the source specifier so the graph builder can
/// follow re-export edges without re-parsing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CachedExportKind {
    /// `export { a, b }` or `export const x = ...`.
    Named,
    /// `export default ...`.
    Default,
    /// `export { a } from "source"` — re-exports specific names from another module.
    ReExportNamed {
        /// The source module specifier.
        source: String,
    },
    /// `export * from "source"` — re-exports everything from another module.
    ReExportWildcard {
        /// The source module specifier.
        source: String,
    },
    /// `export * as ns from "source"` — re-exports another module under a namespace.
    ReExportNamespace {
        /// The source module specifier.
        source: String,
        /// The namespace binding name.
        namespace: String,
    },
}

/// A dynamic `import("...")` expression.
///
/// These are tracked separately from static imports because they create
/// lazy/conditional edges in the dependency graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedDynamicImportRecord {
    /// The module specifier passed to the dynamic import.
    pub specifier: String,
    /// Source span of the dynamic import expression.
    pub span: CachedSpan,
}

/// A single named import binding.
///
/// For `import { foo as bar } from "..."`, `imported` is `"foo"` (the exported
/// name in the source module) and `local` is `"bar"` (the binding in this file).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedImportedName {
    /// The local binding name in the importing file.
    pub local: String,
    /// The original exported name from the source module.
    pub imported: String,
}

/// A single named export binding.
///
/// For `export { foo as bar }`, `local` is `"foo"` (the local name) and
/// `exported` is `"bar"` (the name visible to importers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedExportedName {
    /// The local name within the file.
    pub local: String,
    /// The name visible to importers.
    pub exported: String,
}

/// A byte-offset span in the source file.
///
/// Uses `u32` offsets which support files up to 4 GiB — more than enough for
/// any source file in practice, while keeping the serialized size small.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedSpan {
    /// Byte offset of the first character.
    pub start: u32,
    /// Byte offset one past the last character.
    pub end: u32,
}

/// Classification of a source file by language or format.
///
/// Used by the cache layer to know which parser produced the facts and to
/// select the correct deserializer when reading back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedFileCategory {
    /// A programming language source file.
    Source(CachedLanguage),
    /// A structured data file.
    Data(CachedDataLanguage),
    /// A configuration file (e.g. `.eslintrc`, `tsconfig.json`).
    Config,
    /// A file whose type could not be determined.
    Unknown,
}

/// Programming languages supported by the parser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedLanguage {
    /// `.ts` files.
    TypeScript,
    /// `.tsx` files.
    TypeScriptReact,
    /// `.js` / `.mjs` / `.cjs` files.
    JavaScript,
    /// `.jsx` files.
    JavaScriptReact,
    /// `.rs` files.
    Rust,
    /// `.kt` and `.kts` files.
    Kotlin,
    /// `.php` files.
    Php,
}

/// Structured data formats that FileScope can inspect for dependency edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedDataLanguage {
    /// JSON files.
    Json,
    /// YAML files.
    Yaml,
    /// TOML files.
    Toml,
}

/// Magic bytes identifying a FlatFileCache file on disk.
///
/// Used during `open` to detect corrupted or unrelated files before
/// attempting deserialization.
pub const CACHE_FILE_MAGIC: &[u8; 8] = b"FSCACHE\0";

/// Binary format version for the flat cache file.
///
/// Bump this when the on-disk layout changes in a backwards-incompatible way.
/// Readers reject files whose version does not match.
pub const CACHE_FILE_VERSION: u32 = 1;

/// Top-level structure serialized into the flat cache file.
///
/// Contains the schema version, the stored git revision, and all cached
/// file entries. Serialized via postcard after the magic+version header.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CacheFile {
    /// Schema version string used to detect incompatible cache formats.
    pub schema_version: String,
    /// Git HEAD revision recorded at the last flush.
    pub head_rev: Option<String>,
    /// All cached file fact entries.
    pub entries: Vec<CacheFileEntry>,
}

/// A single entry in the flat cache file.
///
/// Stores the workspace-relative path, the content hash for fast rejection,
/// and the postcard-serialized `CachedFileFact` blob.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CacheFileEntry {
    /// Workspace-relative path of the source file.
    pub path: String,
    /// 8-byte content hash for content-addressed lookup.
    pub hash: [u8; 8],
    /// Postcard-serialized `CachedFileFact` bytes.
    pub data: Vec<u8>,
}

/// Runtime statistics for cache operations.
///
/// Collected during a pipeline run and exposed in timing output so developers
/// can evaluate cache effectiveness and tune cache size.
#[derive(Debug, Clone, Default)]
pub struct CacheStats {
    /// Number of cache hits from the in-memory (tier-1) cache.
    pub tier1_hits: u64,
    /// Number of cache hits from the on-disk (tier-2) cache.
    pub tier2_hits: u64,
    /// Number of cache misses that required a full parse.
    pub misses: u64,
    /// Cumulative microseconds spent reading from the cache.
    pub read_us: u64,
    /// Cumulative microseconds spent writing to the cache.
    pub write_us: u64,
}
