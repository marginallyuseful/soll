//! Cached fact types that are serialized to and from the persistent cache.
//!
//! Every type in this module is designed for compact binary serialization via
//! `postcard`. The types mirror the in-memory fact structures from `soll-core`
//! but use owned `String` fields instead of interned identifiers, because the
//! cache must be readable without access to the original string interner.

use serde::{Deserialize, Serialize};

/// Schema version for the cache format.
///
/// Bump this whenever the serialized layout changes in a backwards-incompatible
/// way. Readers must reject data whose version does not match.
///
/// Version history:
/// - v1: Initial format with entries + collector_fingerprint only.
/// - v2: Added config_hash, resolutions, graph_bytes, extension_index,
///   topology_bytes, and interner_strings for cache consolidation.
/// - v3: Annotation values prefixed with 1-byte [`TypeTag`] discriminant.
///   Old caches without the tag byte are incompatible and discarded.
/// - v5: `CachedGraphEdge.raw_specifier` is always written, so that postcard can
///   decode edges without a specifier. Graph bytes of v4 are discarded.
/// - v6: Edge symbol names are the imported names (not local aliases), and
///   aliased re-exports and namespace re-exports record their names differently.
///   Cached graphs with the old names are discarded.
/// - v7: Added resolution_stamp so resolutions are reused only while every
///   resolution input is unchanged.
/// - v8: the graph invalidation key covers the plugin snapshots that the
///   enabled reducers read, and a graph hit returns the manifest content
///   hashes. Graphs of v7 are discarded.
/// - v11: Python facts get `CachedLanguage::Python` and the annotation tags 26 to 31.
///   The graph gets the Python edges and tag 31. Caches of v10 are discarded.
/// - v12: a Param prefix of a subprocess program word adds a directory dependency.
///   Graphs of v11 are discarded.
/// - v13: the TypeScript replay resolves the imports of script files in every
///   configuration. Resolutions and graphs of v12 are discarded.
/// - v14: a read of a directory with more than 16 files gives tag 32 on the reader
///   instead of one edge for each file. Graphs of v13 are discarded.
/// - v15: Python facts get the keys `python.test_bodies` and `python.helper_bodies`. The edge from a
///   test file to a test file that declares `pytest_plugins` has the kind `PluginDeclaration`. Facts
///   and graphs of v14 are discarded.
/// - v16: Rust facts get the keys `rust.macro_test_count`, `rust.test_macro_defs` and
///   `rust.item_macro_calls`. Facts and graphs of v15 are discarded.
/// - v17: Rust facts count a function or macro body with an attribute whose last path segment is
///   `test`, `rstest` or `test_case` as a test, not only an exact `#[test]`. Facts and graphs of
///   v16 are discarded.
/// - v18: Rust facts of a source file above the parse limit get the key `rust.oversized`. Facts and
///   graphs of v17 are discarded.
/// - v19: A Rust source file up to 2 MiB is parsed. The limit was 100 KiB. Facts and graphs of v18
///   are discarded.
/// - v20: Rust facts count `wasm_bindgen_test` and a `cfg_attr` of a test attribute as a test.
///   Facts and graphs of v19 are discarded.
/// - v21: A Rust file with a syntax tree deeper than 512 levels keeps its imports, exports and
///   annotations. Facts and graphs of v20 are discarded.
/// - v22: The workspace packages are discovered on each run. A v21 graph can come from the
///   packages of an earlier commit. Facts and graphs of v21 are discarded.
/// - v23: A comment between a Rust attribute and its `mod` or `use` item keeps the attribute in
///   the `rust.path_override` and `rust.cfg` facts. The `rust.path_override` fact has one entry
///   for each `mod` declaration of a name. Facts and graphs of v22 are discarded.
/// - v24: A Rust `mod b;` inside an inline `mod a { }` is an import with the specifier `mod a::b`.
///   Facts and graphs of v23 are discarded.
/// - v25: A comment between a Rust attribute and its item keeps the attribute in the test,
///   `cfg(test)` and `macro_use` facts. The `rust.cfg` fact of a `mod` name that is declared
///   more than once has the condition of each declaration. Facts and graphs of v24 are discarded.
/// - v26: A `tsconfig*.json` file has an edge to each file that its `extends` chain reads, also a
///   package name, an array entry or a file that is not named `tsconfig*.json`. Facts and graphs
///   of v25 are discarded.
/// - v27: The collector fingerprint stored with a fact covers the root-relative path of the file,
///   because the facts of a file depend on its name and folder. Facts and graphs of v26 are
///   discarded.
/// - v28: A literal path to compiled JavaScript output gives an edge to its TypeScript source.
///   Facts and graphs of v27 are discarded.
/// - v29: A TypeScript `import x = require(...)` declaration is a module edge. Facts and graphs of
///   v28 are discarded.
/// - v30: A change of a JavaScript file that sits beside its declaration file selects the importers of the
///   declaration. Facts and graphs of v29 are discarded.
/// - v31: A Rust `mod r#name;` resolves to `name.rs`. Facts and graphs of v30 are discarded.
/// - v32: A workspace import that the root tsconfig paths or a custom export condition map to the source has
///   an edge to that source and keeps its package dependency. Facts and graphs of v31 are discarded.
/// - v33: A dynamic import with a fixed directory or file name has an edge to each file that matches.
///   Facts and graphs of v32 are discarded.
/// - v34: An import of git-ignored build output of a workspace package has an edge to its source.
///   Facts and graphs of v33 are discarded.
/// - v35: The `rust.path_override` fact has the path of a `#[cfg_attr(<cfg>, path = "...")]`
///   attribute. Facts and graphs of v34 are discarded.
/// - v36: A Rust `macro_rules!` body records each call of another macro, also in a macro_rules
///   inside a macro call, and an include in such a macro_rules is also an include of the file that
///   holds the macro call. A call of an include alias is also a call of the macro with that name.
///   Facts and graphs of v35 are discarded.
/// - v37: The generated file of a SvelteKit route, a Nuxt ESLint config or a Prisma client has an edge to the
///   files that generate it. Facts and graphs of v36 are discarded.
/// - v38: A tsconfig has an edge to a deleted `extends` base that has no tsconfig name, or no
///   extension. Graphs of v37 are discarded.
/// - v39: A Rust item path resolves to the longest prefix that names a module file. The
///   `rust.path_refs` fact has the paths and the `CARGO_BIN_EXE_<name>` names that a Rust file
///   uses without a top-level `use`. Facts and graphs of v38 are discarded.
/// - v40: A `./` specifier resolves from the folder of the importing file, then through the
///   `rootDirs` of its governing tsconfig or jsconfig. The edge to the repository-root file stays
///   until a file next to the importer takes the specifier. Resolutions and graphs of v39 are
///   discarded.
/// - v41: An import through a relative alias replacement of a Vite or Vitest config has an edge to
///   the file of the replacement. Graphs of v40 are discarded.
/// - v46: A `.css` file with an `@import` has a fact with one side-effect import per `@import`. A
///   bare stylesheet target resolves next to the importer. The resolution of a stylesheet import
///   does not depend on the scripts in its folder. Facts and graphs of v41 are discarded.
/// - v48: A `require(...)` call with an argument that is not a string literal, or that spreads its
///   arguments, gives an unresolved-import diagnostic. So do `require.resolve(...)`,
///   `module.require(...)` and a call of `createRequire(...)(...)` with such an argument. A
///   `require` that a function parameter or a local declaration shadows gives no diagnostic. A
///   `require` of a template without parts or of a parenthesised literal has an edge. A Rust file
///   of a package outside a root Cargo workspace resolves the path dependencies of its own
///   manifest, also in a target table, in `[build-dependencies]` and through
///   `workspace = true`. Facts and graphs of v46 are discarded.
/// - v49: A Rust file of a root package that a workspace table does not list as `.` in its
///   members gets path edges. Graphs of v48 are discarded.
/// - v50: A Vitest config gives setupFiles as a string, globalSetup as an array, and the test options of a
///   function form or of mergeConfig. These two forms read no alias and keep the default include next to
///   a part with projects. A Vitest config in a subdirectory resolves files against its package
///   root, a Jest config resolves <rootDir> and rootDir, and a Playwright spec has an edge to its config.
///   Facts and graphs of v49 are discarded.
/// - v51: A `workspace = true` dependency of a Cargo member names the crate at the `path` of its
///   `[workspace.dependencies]` entry, also when that entry renames the package. Graphs of v50 are
///   discarded.
/// - v52: A `use super::…` in a child module of a file that a `#[path]` attribute loads has an
///   edge to that file. Graphs of v51 are discarded.
/// - v53: The `rust.path_refs` fact has the `CARGO_BIN_EXE_<name>` name that a `concat!` of string
///   literals joins, next to the first literal. Facts and graphs of v52 are discarded.
/// - v54: An import of `./x.js` has an edge to `x.js` on disk beside its TypeScript edge. An extensionless
///   relative import has an edge to each script beside the resolved file with the same stem when the
///   default Vite, Node or TypeScript order, or the Jest order in a repository with a Jest config or
///   dependency, tries that extension before the extension of the
///   resolved file. An import of a folder through `.`, `..` or a trailing slash has the same edges for
///   `index`. An import of `x.d.ts` without a JavaScript extension has an edge to `x.jsx`. An import
///   through tsconfig paths, an alias, also a relative one, or a workspace package has the same
///   sibling edges. Graphs of v53 are discarded.
/// - v55: A Rust path to an item of the crate root, of the root of a `main.rs` tree or of the parent
///   module has an edge to the file that declares the item, after the probe of the module file
///   finds no file. A top-level `use super::item` has the same edge. The edge to a crate root is
///   left out only when the module tree of that root is readable and one tree has the file. A
///   tree is unreadable when it has an item macro call, an `include!`, a `mod x;` in a block or an
///   inline module, or an attribute that is not built in. A `rust.tree_items` fact has these
///   items of a Rust file. A `#[path]` or `#[cfg_attr(.., path = ..)]` attribute with a raw
///   string gives a module edge. Facts and graphs of v54 are discarded.
/// - v56: A GitHub Actions step that runs a `./` path or names a file in its `run` command has an
///   edge to that file. Facts and graphs of v55 are discarded.
/// - v57: A `.scss` or `.less` file with an `@use`, `@forward`, `@import` or `@include meta.load-css`
///   has a fact with its load specifiers, and a stylesheet has an edge to each file that the lookup
///   rules of Sass and Less find. The reducer reads the Vite or Vitest config file itself for the
///   load paths, so a config has no fact for them. Facts and graphs of v56 are discarded.
/// - v59: A test has an edge to the snapshot baselines, the image snapshots, the input of a type
///   checker and the declared bundle that it reads. Facts and graphs of v58 are discarded.
/// - v60: The `rust.path_refs` fact also has a path that starts with a crate name in the argument
///   of a macro, in a `macro_rules!` body and in a derive list. Facts and graphs of v59 are
///   discarded.
/// - v61: A Vitest config that returns from a loop body has the include, setup and config
///   references of that return. A config with several returns keeps a typecheck or benchmark
///   exclude pattern only when every return has it. The `vitest_config` fact changes, so
///   FACTS_EXTRACTION_VERSION is 30. Facts and graphs of v60 are discarded.
/// - v62: A Playwright spec has an edge to the config that names its test directory. Graphs of
///   v61 are discarded.
/// - v63: The Jest extension order also applies to a repository with a dependency on a package that
///   runs Jest (`react-scripts`, `@craco/craco`, `@nx/jest`, `@swc/jest`, `@angular-builders/jest`,
///   `@react-native/jest-preset`) and to a `package.json` that starts with a byte order mark. Each
///   name that turned the order on before still turns it on. Graphs of v62 are discarded.
/// - v64: A graph has an edge from an imported symlink to its target inside the repository.
///   Graphs of v63 are discarded. Facts do not change, so FACTS_EXTRACTION_VERSION stays 30.
/// - v65: A Rust `use crate::..` declaration that no file path resolves, for example a path through
///   a `#[path]` module, has an edge to the file of the deepest module that the path reaches. The
///   edge comes from the graph. No stored fact changes. Graphs of v64 are discarded.
/// - v66: The changed set of a local run has the paths of one `git status` call. The file list of a
///   working tree stays as in v65. Graphs of v65 are discarded.
/// - v69: The facts of a tracked symlink come from the file that it points to, not from the link text.
///   Graphs of v68 are discarded. A stored fact keeps its shape, so FACTS_EXTRACTION_VERSION does
///   not change.
/// - v81: A type checker project reads `${configDir}` in `include` and `files` as the folder of the
///   project, a checker call with an options object that has a spread reads the named project and
///   the whole package, and a `tsc -b` run also reads the files of the projects that it names and
///   references.
///   FACTS_EXTRACTION_VERSION is 31. Facts and graphs of v80 are discarded.
/// - v82: A `node` command in a GitHub Actions step has an edge to the file that Node loads for the
///   named path: the path with `.js`, `.json` or `.node`, the `main` file of the folder, or the
///   folder index. The new annotation `gha.run_node` names these paths. The new annotation
///   `gha.run_unknown_directory` names a step with a working directory that has an expression.
///   The `gha.run_node` fact changes, so FACTS_EXTRACTION_VERSION is 32. Facts and graphs of v81 are
///   discarded.
/// - v88: The `include` of a Vitest config that names a constant, spreads an array, is a
///   ternary or has an element that cannot be read gives the test an edge to the config. A
///   config that exports an imported value or re-exports the default of a module gives the
///   same edge. A merged config that imports a layer, and a config that exports an imported
///   value, read the include and the setup files of the imported module. An include with a
///   relative prefix matches the path below the config folder. An include that cannot be read
///   adds an open pattern note to `skipped`. The `vitest_config` fact changes, so
///   FACTS_EXTRACTION_VERSION is 36. The numbers v83 to v87 are reserved for open pull
///   requests. Facts and graphs of v82 are discarded.
/// - v96: A Sass file with `meta.load-css($url: ...)` or `meta.load_css(...)` has the load
///   specifier in `stylesheet.loads`. FACTS_EXTRACTION_VERSION is 39. Facts and graphs of v95 are
///   discarded.
/// - v97: The `rust.path_refs` fact has a `crate::`, `self::` or `super::` path of a `use`, `mod`,
///   `fn` or `impl` item in the argument of a macro. A `use` in such an argument has an edge to
///   the file that defines the imported item, next to the edge of main. FACTS_EXTRACTION_VERSION
///   is 40. Facts and graphs of v96 are discarded.
/// - v98: The `rust.path_refs` fact also has a rooted use path, a use of a crate root item and a
///   concat name that nests another concat or holds a comment. A crate that a dependency alias
///   renames has an edge to its entry file. FACTS_EXTRACTION_VERSION is 41. Facts and graphs of
///   v97 are discarded.
/// - v99: A Rust file module in an inline module that has a `#[path]` attribute has an edge to its
///   file, and a crate path through a `#[path]` module also has an edge to the file of that
///   module when a file at the default place exists. The `rust.kind` and `rust.path_override`
///   keys of such a module carry the path in the segment of the inline module, so
///   FACTS_EXTRACTION_VERSION is 42. Such a path also has an edge to each cfg variant of a `#[path]`
///   module and to each file below the first `#[path]` module. Facts and graphs of v97 are
///   discarded.
/// - v101: The version-reader rules of the Cargo selection changed. The number v100 is
///   reserved for open pull requests. Graphs of v99 are discarded.
/// - v109: A changed dependency declaration selects all users of the crates with that name.
///   The numbers v100 and v103 to v108 are reserved for open pull requests. Graphs of v101
///   are discarded.
/// - v111: Two packages with one crate root file get their own resolver in the reducer. Numbers 100
///   to 110 are reserved for other builds. FACTS_EXTRACTION_VERSION is 43. Facts and graphs of v110
///   are discarded.
/// - v113: A `crate::` path in a file of a test, bench or example target has an edge to the module
///   file of that target, after the edges of the `src/` module. No stored fact changes, so
///   FACTS_EXTRACTION_VERSION stays 43. The number v112 is reserved for an open pull request.
///   Graphs of v111 are discarded.
/// - v115: A lockfile hash keeps each package of a shared name. The name has one hash built from
///   all its packages. Numbers 112 and 114 are reserved for other builds. No stored fact changes,
///   so FACTS_EXTRACTION_VERSION stays 43. Cached hashes of v113 are discarded.
/// - v116: A lockfile hash covers the edges inside a dependency cycle and the peer instance that a
///   pnpm edge targets. Number 114 is reserved for another build. No stored fact changes, so
///   FACTS_EXTRACTION_VERSION stays 43. Cached hashes of v115 are discarded.
/// - v117: The Cargo selection compares the dependency closure of each changed request and each
///   changed lock entry. It also selects the Rust files of a package that lie outside its folder,
///   with the `#[path]` literals in the tokens of a macro. FACTS_EXTRACTION_VERSION is 48: the
///   include facts hold those literals and the inline modules and attributes that the walk cannot
///   follow. The facts also read a raw name such as `r#cfg`, `r#macro_use` or `r#include_str`
///   like the plain name. The number v112 is void. Number v114 is reserved
///   for another change. Graphs of v116 are discarded.
/// - v118: A graph has an edge from a relative import or re-export through a symlinked folder to
///   the file in the real folder, next to the edges of main. FACTS_EXTRACTION_VERSION is 49.
///   Facts and graphs of v117 are discarded.
/// - v119: A graph that the napi build stores has the annotations of the plugin reducers, such as
///   the directory annotation of the read-inputs reducer. The napi build of v118 stored the graph
///   without them, and the CLI read that graph from the shared cache. At the default config, the
///   CLI then selected fewer tests than a CLI run without cache. No stored fact changes, so
///   FACTS_EXTRACTION_VERSION stays 49. Graphs of v118 are discarded.
/// - v120: A Rust file has an edge to each file that it reads at run time below
///   `CARGO_MANIFEST_DIR`, and to the binaries of each package that it builds with Cargo. A
///   directory that it reads is an annotation. FACTS_EXTRACTION_VERSION is 50. Facts and graphs of
///   v119 are discarded.
pub const CACHE_SCHEMA_VERSION: u32 = 120;

/// A single key-value annotation entry in the cached format.
///
/// Stores the annotation key and its raw postcard-serialized value bytes.
/// This is the cache representation of [`soll_core::annotations::Annotation`].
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
    pub all_specifiers_type: bool,
    /// Whether this import has no bindings (`import "./side-effect"`).
    pub is_side_effect: bool,
    /// Whether this import came from a dynamic `import()` expression.
    ///
    /// Added in the dynamic-import-edges change. Defaults to `false` when
    /// deserializing caches written before this field existed.
    #[serde(default)]
    pub is_dynamic: bool,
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
    pub all_specifiers_type: bool,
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
    /// `.yml` and `.yaml` files under `.github/workflows/` and `.github/actions/*/`.
    GitHubActions,
    /// `.py` files.
    Python,
}

/// Structured data formats that Soll can inspect for dependency edges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CachedDataLanguage {
    /// JSON files.
    Json,
    /// YAML files.
    Yaml,
    /// TOML files.
    Toml,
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
    /// Cache key in `directory_prefix\0specifier` format, with a `\0file_name`
    /// suffix when a reducer resolves per importing file.
    pub key: String,
    /// The cached resolution result.
    pub resolution: CachedResolution,
}

/// Top-level container for the resolution cache file.
///
/// Serialized via postcard and stored in per-commit manifests.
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
/// Stored in per-commit manifests. Invalidated when the file set hash changes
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
/// Stored in per-commit manifests. The invalidation key covers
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
    pub topology: soll_core::WorkspaceTopology,
}

// ─── Graph cache types ────────────────────────────────────────────────────────

/// Top-level container for the graph cache file.
///
/// Serialized via postcard and stored in per-commit manifests. Contains the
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
    /// Diagnostics of the build that made this graph.
    ///
    /// The default applies only to a self-describing format such as JSON. A
    /// postcard payload without this field does not decode, and the caller
    /// then builds the graph again.
    #[serde(default)]
    pub diagnostics: Vec<CachedDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CachedDiagnostic {
    pub code_name: String,
    pub message: String,
    pub file: Option<String>,
    pub span_start_end: Option<(u32, u32)>,
    pub line_column: Option<(u32, u32)>,
    pub help: Option<String>,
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
    /// Raw import specifier as written in source (e.g. `"./utils"`, `"@/utils"`).
    ///
    /// `None` means the edge was not produced by an import statement
    /// (synthetic config or structural edge). `#[serde(default)]` keeps
    /// caches written by older binaries — which lack this field — readable.
    #[serde(default)]
    pub raw_specifier: Option<String>,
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

// ─── Git-aware cache types ──────────────────────────────────────────────────

/// Per-commit manifest mapping every discovered file to its cached fact's content hash.
///
/// Manifests are the index layer of the git-aware cache. Each manifest captures the
/// complete set of files known at a particular commit. Combined with the content-addressed
/// blob store, a manifest alone can reconstruct the full cache state for that commit.
///
/// As of v2, manifests also carry context-dependent caches (resolution, graph,
/// extension index, topology, interner) so all cache data for a commit travels
/// together in a single artifact.
///
/// Serialized with postcard, then compressed with zstd before writing to disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// Schema version for forward compatibility. Manifests with mismatched versions are rejected.
    pub schema_version: u32,
    /// xxHash3-64 fingerprint of the active collector set at write time.
    /// Manifests with mismatched fingerprints are ignored — the cached facts may be
    /// missing annotations from a newly-enabled collector.
    pub collector_fingerprint: [u8; 8],
    /// xxHash3-64 hash of the `SollConfig` at write time.
    ///
    /// Used to reject manifests produced under a different configuration
    /// (e.g. changed tsconfig paths, different reducer set). Zero when no
    /// configuration was active.
    #[serde(default)]
    pub config_hash: u64,
    /// Sorted entries: (root-relative path, content_hash). One per tracked file.
    pub entries: Vec<(String, [u8; 8])>,
    /// Resolution cache entries from this build.
    ///
    /// `None` on cold builds, when resolution was skipped, or for v1 manifests
    /// (deserialized with `serde(default)`).
    #[serde(default)]
    pub resolutions: Option<Vec<ResolutionCacheEntry>>,
    /// Postcard-serialized `GraphCacheFile` from this build.
    ///
    /// `None` when the tree was dirty, the graph was not built, or for v1 manifests.
    #[serde(default)]
    pub graph_bytes: Option<Vec<u8>>,
    /// Extension index entries: `(specifier_key, resolved_path)`.
    ///
    /// `None` on cold builds or for v1 manifests.
    #[serde(default)]
    pub extension_index: Option<Vec<(String, String)>>,
    /// Postcard-serialized `WorkspaceTopology` from this build.
    ///
    /// `None` on cold builds or for v1 manifests.
    #[serde(default)]
    pub topology_bytes: Option<Vec<u8>>,
    /// Persisted interner string table, ordered by `InternId`.
    ///
    /// Seeds `ConcurrentInterner` on warm starts to avoid per-string allocation
    /// overhead. Never stale — safe to use from ancestor manifests and across
    /// worktrees. Excluded from packs (`None`).
    #[serde(default)]
    pub interner_strings: Option<Vec<String>>,
    /// Hash of every input the resolutions were computed from.
    ///
    /// Resolutions are reused only when the current stamp is equal. `None`
    /// for manifests written without resolution data.
    #[serde(default)]
    pub resolution_stamp: Option<[u8; 8]>,
}

/// Result of resolving the best available manifest for the current HEAD.
///
/// Produced by [`crate::git_cache::GitCache::resolve_manifest`] after walking commit ancestry.
/// The `changed_since` field is the key optimization: it narrows which files
/// need content verification vs. which can trust the manifest entry directly.
///
/// As of v2, also carries context-dependent cache data (resolution, graph,
/// extension index, topology, interner) from the matched manifest.
#[derive(Debug, Clone)]
pub struct ResolvedManifest {
    /// The commit OID this manifest was written for.
    pub commit: [u8; 20],
    /// Files changed between the manifest's commit and HEAD, as root-relative paths.
    /// `None` when the manifest commit equals HEAD (exact hit — tier-1 for everything).
    /// `Some(vec)` for ancestor manifests — files in the vec need content verification.
    pub changed_since: Option<Vec<String>>,
    /// The manifest's entries: path → content_hash.
    pub entries: Vec<(String, [u8; 8])>,
    /// Collector fingerprint from the manifest, for validation against the active set.
    pub collector_fingerprint: [u8; 8],
    /// xxHash3-64 hash of the `SollConfig` at manifest write time.
    ///
    /// Used by callers to reject manifests produced under a different configuration.
    pub config_hash: u64,
    /// Resolution cache entries from the matched manifest.
    ///
    /// `None` when the manifest has no resolution data (cold build, v1 manifest).
    pub resolutions: Option<Vec<ResolutionCacheEntry>>,
    /// Postcard-serialized `GraphCacheFile` from the matched manifest.
    ///
    /// `None` when the manifest has no graph data (dirty tree, v1 manifest).
    pub graph_bytes: Option<Vec<u8>>,
    /// Extension index entries from the matched manifest.
    ///
    /// `None` when the manifest has no extension index (cold build, v1 manifest).
    pub extension_index: Option<Vec<(String, String)>>,
    /// Postcard-serialized `WorkspaceTopology` from the matched manifest.
    ///
    /// `None` when the manifest has no topology data (cold build, v1 manifest).
    pub topology_bytes: Option<Vec<u8>>,
    /// Persisted interner string table from the matched manifest.
    ///
    /// `None` when the manifest has no interner data (cold build, v1 manifest, pack).
    pub interner_strings: Option<Vec<String>>,
    /// Stamp of the inputs the manifest's resolutions were computed from.
    pub resolution_stamp: Option<[u8; 8]>,
}

/// Magic bytes identifying a cache pack file.
pub const PACK_MAGIC: &[u8; 8] = b"FSCPACK\0";

/// Binary format version for pack files.
pub const PACK_VERSION: u32 = 1;

/// Self-contained bundle of a manifest and its referenced blobs for CI transfer.
///
/// A pack is the transport unit for external cache exchange (CI artifacts, future
/// remote cache service). It contains everything needed to seed a cache: the
/// manifest defines which blobs are needed, and the blobs carry the actual facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pack {
    /// The manifest for this commit.
    pub manifest: Manifest,
    /// Content-addressed blobs: (content_hash, postcard-serialized CachedFileFact bytes).
    pub blobs: Vec<([u8; 8], Vec<u8>)>,
}
