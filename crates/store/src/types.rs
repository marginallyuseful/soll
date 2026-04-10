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

// ─── Compact cache entry types (v2 format) ──────────────────────────────────

/// Compact cached file fact — uses u32 string-table indices instead of String.
///
/// This is the on-disk representation for cache format v2. All string fields
/// are replaced with u32 indices into the string table stored in the cache
/// file header. This eliminates per-string allocation on load and enables
/// the persisted-interner optimization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedFileFact {
    /// String-table index of the workspace-relative path.
    pub path: u32,
    /// 8-byte content hash (xxHash64).
    pub content_hash: [u8; 8],
    /// File category (unchanged from full format — no strings inside).
    pub category: CachedFileCategory,
    /// Static imports with u32 string references.
    pub imports: Vec<CompactCachedImportRecord>,
    /// Export declarations with u32 string references.
    pub exports: Vec<CompactCachedExportRecord>,
    /// Dynamic imports with u32 string references.
    pub dynamic_imports: Vec<CompactCachedDynamicImportRecord>,
    /// Annotations with u32 key references (value bytes unchanged).
    pub annotations: Vec<CompactCachedAnnotation>,
    /// Collector fingerprint (unchanged — not a string).
    pub collector_fingerprint: [u8; 8],
}

/// Compact static import record — all string fields replaced with u32 indices.
///
/// Mirrors [`CachedImportRecord`] but stores every string (specifier, bindings)
/// as an index into the file-level string table, reducing allocation overhead
/// on cache load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedImportRecord {
    /// String-table index of the module specifier.
    pub specifier: u32,
    /// Named import bindings.
    pub names: Vec<CompactCachedImportedName>,
    /// String-table index of the default import binding, if any.
    pub default: Option<u32>,
    /// String-table index of the namespace binding, if any.
    pub namespace: Option<u32>,
    /// Whether this is `import type { ... }`.
    pub is_type_only: bool,
    /// Whether this is a side-effect-only import.
    pub is_side_effect: bool,
    /// Source span of the import statement.
    pub span: CachedSpan,
}

/// Compact export record — all string fields replaced with u32 indices.
///
/// Mirrors [`CachedExportRecord`] but stores re-export source specifiers and
/// namespace names as string-table indices rather than owned `String` values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedExportRecord {
    /// Export kind with u32 source references for re-exports.
    pub kind: CompactCachedExportKind,
    /// Exported name bindings.
    pub names: Vec<CompactCachedExportedName>,
    /// Whether this is `export type { ... }`.
    pub is_type_only: bool,
    /// Source span.
    pub span: CachedSpan,
}

/// Compact export kind discriminant — re-export source specifiers are u32 indices.
///
/// Mirrors [`CachedExportKind`] but uses string-table indices in all variants
/// that carry a source module specifier or namespace name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CompactCachedExportKind {
    /// `export { a, b }` or `export const x = ...`.
    Named,
    /// `export default ...`.
    Default,
    /// `export { a } from "source"`.
    ReExportNamed {
        /// String-table index of the source module specifier.
        source: u32,
    },
    /// `export * from "source"`.
    ReExportWildcard {
        /// String-table index of the source module specifier.
        source: u32,
    },
    /// `export * as ns from "source"`.
    ReExportNamespace {
        /// String-table index of the source module specifier.
        source: u32,
        /// String-table index of the namespace binding name.
        namespace: u32,
    },
}

/// Compact dynamic import record — specifier replaced with a u32 index.
///
/// Mirrors [`CachedDynamicImportRecord`] but stores the specifier as a
/// string-table index to avoid per-entry allocation on cache load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedDynamicImportRecord {
    /// String-table index of the module specifier.
    pub specifier: u32,
    /// Source span.
    pub span: CachedSpan,
}

/// Compact named import binding — both names replaced with u32 indices.
///
/// Mirrors [`CachedImportedName`] but stores the local and imported names as
/// string-table indices rather than owned `String` values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedImportedName {
    /// String-table index of the local binding.
    pub local: u32,
    /// String-table index of the imported name from the source module.
    pub imported: u32,
}

/// Compact named export binding — both names replaced with u32 indices.
///
/// Mirrors [`CachedExportedName`] but stores the local and exported names as
/// string-table indices rather than owned `String` values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedExportedName {
    /// String-table index of the local name.
    pub local: u32,
    /// String-table index of the exported name visible to importers.
    pub exported: u32,
}

/// Compact annotation entry — key replaced with a u32 index, value bytes unchanged.
///
/// Mirrors [`CachedAnnotation`] but stores the annotation key as a string-table
/// index. The raw postcard-serialized value bytes are kept as-is because they are
/// already compact and their structure is opaque to the cache layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompactCachedAnnotation {
    /// String-table index of the annotation key.
    pub key: u32,
    /// Raw postcard-serialized value bytes (unchanged).
    pub value: Vec<u8>,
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
pub const CACHE_FILE_VERSION: u32 = 2;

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

// ─── Resolution cache types ───────────────────────────────────────────────────

/// Serialization-stable mirror of the in-memory `CacheScope` enum.
///
/// Kept in the store crate (no dependency on graph crate) so the cache
/// schema can evolve independently. Variants map 1-to-1 with the live
/// enum so conversion is a straightforward `match`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedCacheScope {
    /// ExactMatch — always incrementally safe regardless of file set changes.
    Core,
    /// FileLocal reducers — invalidated per-file, fully on file set change.
    FileLocal,
    /// Topology/config-dependent reducers — kept when topology unchanged.
    ///
    /// Corresponds to [`CacheScope::TopologyDependent`] in the graph crate.
    /// Entries survive source-only changes and are only discarded when the
    /// topology invalidation key changes (i.e. a package.json or lockfile
    /// was added, removed, or edited).
    TopologyDependent,
    /// Global reducers — invalidated on any change.
    Global,
}

/// A single cached specifier resolution result.
///
/// Stored in the resolution cache keyed by `(directory, specifier)`.
/// All fields are strings (not InternIds) so the cache is self-contained
/// across runs where the interner is rebuilt from scratch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedResolution {
    /// Root-relative path of the resolved file, or empty for External/Unresolved.
    pub resolved_path: String,
    /// Name of the reducer that produced this resolution (e.g. "ExactMatch").
    pub reducer_name: String,
    /// Whether this resolved to an external package (not a project file).
    pub is_external: bool,
    /// Package name if `is_external` is true, empty otherwise.
    pub external_package: String,
    /// Cache scope of the reducer that produced this resolution.
    pub scope: CachedCacheScope,
}

/// A single entry in the resolution cache file.
///
/// Pairs the cache key with its resolution result for bulk serialization.
/// The composite key encodes both the lookup directory and the raw specifier
/// so that the full `(directory, specifier)` identity is preserved on disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolutionCacheEntry {
    /// Cache key in `directory_prefix\0specifier` format.
    pub key: String,
    /// The cached resolution result.
    pub resolution: CachedResolution,
}

/// Top-level container for the resolution cache file.
///
/// Serialized to `.filescope/cache.resolutions` via postcard.
/// The `invalidation_key` acts as a coarse guard: if it mismatches
/// on load the entire file is discarded and the resolver starts cold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolutionCacheFile {
    /// Invalidation key: hash of (sorted file set, active reducer names, config).
    ///
    /// If this doesn't match on load, the entire cache is discarded.
    pub invalidation_key: [u8; 8],
    /// Resolution entries keyed by `directory\0specifier`.
    pub entries: Vec<ResolutionCacheEntry>,
}

// ─── Extension index cache types ─────────────────────────────────────────────

/// Cached extension index file.
///
/// The extension index is a pure function of the file set. Persisted to
/// `.filescope/cache.ext-index`. Invalidated when the file set hash changes
/// (file added, removed, or renamed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtensionIndexCacheFile {
    /// Order-independent hash of the file set.
    ///
    /// Computed via XOR of per-path xxh3 hashes so the result is independent
    /// of iteration order. A changed hash means the extension index must be
    /// rebuilt.
    pub invalidation_key: [u8; 8],
    /// Extension index entries: `(specifier_key, resolved_path)`.
    ///
    /// Each entry maps a bare module specifier (without extension) to the
    /// on-disk path of the file that satisfies the probe. Stored as a flat
    /// `Vec` for compact postcard serialization; converted to an
    /// `FxHashMap` on load.
    pub entries: Vec<(String, String)>,
}

// ─── Topology cache types ─────────────────────────────────────────────────────

/// Cached workspace topology file.
///
/// Persisted to `.filescope/cache.topology`. The invalidation key covers
/// both the file set (which package.json files exist) and the content
/// hashes of all package.json files (workspace declarations, exports maps).
///
/// On a cache hit the ~107ms topology discovery is skipped entirely.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopologyCacheFile {
    /// Invalidation key covering file set + package.json content hashes.
    ///
    /// Computed as xxHash3-64 over the order-independent file set hash followed
    /// by per-package.json content hashes sorted by path, so the key changes
    /// whenever a package.json is added, removed, or edited.
    pub invalidation_key: [u8; 8],
    /// The cached workspace topology.
    pub topology: filescope_core::WorkspaceTopology,
}

// ─── Graph cache types ────────────────────────────────────────────────────────

/// Top-level container for the graph cache file.
///
/// Serialized to `.filescope/cache.graph` via postcard. Contains the
/// pre-reducer `ImportGraph` with all `FileId`s converted to string indices
/// so the cache is self-contained without a live interner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphCacheFile {
    /// Invalidation key: hash of (facts revision, file set, config).
    ///
    /// If this doesn't match on load, the entire cache is discarded.
    pub invalidation_key: [u8; 8],
    /// All interned strings, indexed by InternId value.
    ///
    /// Position in this vec corresponds to the original `InternId(idx)` from
    /// the build run. Edges and nodes reference positions in this vec.
    pub strings: Vec<String>,
    /// Graph nodes — one entry per file tracked in the graph.
    pub nodes: Vec<CachedGraphNode>,
    /// Edge arena — all import edges in insertion order.
    pub edges: Vec<CachedGraphEdge>,
    /// Forward adjacency: `(file_string_idx, [edge_indices])`.
    ///
    /// Each element maps a file (by its index into `strings`) to the indices
    /// of its outgoing edges in the `edges` vec.
    pub forward: Vec<(u32, Vec<u32>)>,
    /// Reverse adjacency: `(file_string_idx, [edge_indices])`.
    ///
    /// Each element maps a file (by its index into `strings`) to the indices
    /// of edges that point *into* it, enabling fast reverse traversal.
    pub reverse: Vec<(u32, Vec<u32>)>,
    /// External package nodes.
    pub external_nodes: Vec<CachedExternalNode>,
    /// External imported-by: `(package_name, [importing_file_string_indices])`.
    ///
    /// Captures which project files import each external package so that
    /// reverse queries across the package boundary remain fast after a warm load.
    pub external_imported_by: Vec<(String, Vec<u32>)>,
}

/// A cached graph node representing a single file in the import graph.
///
/// Stores the minimum information needed to reconstruct a live `GraphNode`
/// without re-parsing: the interned path index, the root-relative path string,
/// and any collector-contributed annotations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedGraphNode {
    /// String index for the file's interned path (index into `GraphCacheFile.strings`).
    pub file_id_idx: u32,
    /// Root-relative path of the file.
    pub path: String,
    /// Serialized annotations (e.g. barrel classification).
    ///
    /// Reuses `CachedAnnotation` so the encoding matches the fact-cache format
    /// and no additional serialization logic is needed.
    pub annotations: Vec<CachedAnnotation>,
}

/// A cached graph edge representing an import relationship between two files.
///
/// All file identities are stored as indices into `GraphCacheFile.strings`
/// rather than live `FileId` values, making the cache fully self-contained.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedGraphEdge {
    /// String index of the importing file (index into `GraphCacheFile.strings`).
    pub from_idx: u32,
    /// String index of the imported file (index into `GraphCacheFile.strings`).
    pub to_idx: u32,
    /// Edge kind as a string (e.g. "Resolved", "Unresolved", "Dynamic").
    ///
    /// Stored as a string so the cache format is not tied to the live enum layout.
    pub kind: String,
    /// Whether this is a type-only import (`import type { ... }`).
    pub is_type_only: bool,
    /// Symbol names flowing through this edge, empty if none were tracked.
    pub symbols: Vec<String>,
    /// Whether this is a wildcard re-export (`export * from "..."`).
    pub is_wildcard: bool,
}

/// A cached external package node.
///
/// Captures the set of project files that import a given external package.
/// Stored separately from `CachedGraphNode` because external packages have no
/// path on disk and are keyed by name only.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedExternalNode {
    /// Package name (e.g. `"react"`, `"@scope/pkg"`).
    pub name: String,
    /// String indices of files (into `GraphCacheFile.strings`) that import this package.
    pub imported_by: Vec<u32>,
}
