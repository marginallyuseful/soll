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
    /// Test cases (describe/it/test blocks) found in the file.
    pub test_cases: Vec<CachedTestCaseRecord>,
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

/// A test case block (describe, it, or test).
///
/// Used by the affected-set algorithm to determine which specific tests
/// need to run when a dependency changes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedTestCaseRecord {
    /// Whether this is a describe block, it block, or test block.
    pub kind: CachedTestCaseKind,
    /// The test description string (first argument to describe/it/test).
    pub name: String,
    /// Symbols from imports that are referenced inside this test case.
    pub symbols_used: Vec<String>,
    /// Source span of the test case block.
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

/// The kind of test case block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedTestCaseKind {
    /// A `describe(...)` block grouping related tests.
    Describe,
    /// An `it(...)` test case.
    It,
    /// A `test(...)` test case.
    Test,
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

/// A specifier resolution result in serialization-stable form.
///
/// Mirrors [`SpecifierResolution`] from `filescope-graph` but uses owned
/// `String` paths instead of run-local `InternId`s, so values survive
/// cache round-trips across separate pipeline runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedResolution {
    /// Resolved to a source file in the workspace.
    Resolved {
        /// Workspace-relative path of the resolved target file.
        path: String,
    },
    /// Resolved to an external (third-party) package.
    External {
        /// Package name (e.g. `"react"`, `"@scope/pkg"`).
        package_name: String,
    },
    /// Could not be resolved by any reducer.
    Unresolved,
    /// This reducer does not handle this specifier; pass to the next one.
    Skip,
}

/// Composite cache key for a specifier resolution result.
///
/// Uniquely identifies a resolution because:
/// - **`reducer_name`** — different reducers may resolve the same specifier differently.
/// - **`specifier`** — the import string being resolved.
/// - **`from_dir`** — the directory of the importing file (relative specifiers resolve
///   differently in different directories).
/// - **`context_fingerprint`** — opaque hash of reducer-specific external state
///   (e.g. file-set cardinality, workspace topology). When external state changes,
///   the fingerprint changes, causing all entries for that reducer to miss.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ResolutionCacheKey {
    /// Name of the reducer that produced this resolution.
    pub reducer_name: String,
    /// The import specifier string (e.g. `"./utils"`, `"react"`).
    pub specifier: String,
    /// Directory of the importing file, workspace-relative.
    pub from_dir: String,
    /// Optional fingerprint of external state the reducer depends on.
    pub context_fingerprint: Option<[u8; 8]>,
}
