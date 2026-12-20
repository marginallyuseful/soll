//! Core trait and supporting types for the fact collector plugin system.
//!
//! This module defines the contract that all fact collectors implement.
//! Collectors are named, language-scoped pattern detectors that walk the oxc
//! AST after the core parse and contribute additional facts to the pipeline.

use std::collections::HashMap;

use soll_core::annotations::Annotations;
use soll_core::{
    category::Language, DiagnosticBag, FileId, Interner, ModuleSpecifier, RootRelativePath, Span,
};
use soll_parser::types::ImportRecord;

/// Language-specific AST payload passed to a fact collector.
///
/// Each variant carries the parsed AST for a specific language. Collectors
/// that only understand TypeScript match on `AstContext::TypeScript` and
/// return `CollectorOutput::default()` for all other variants, making it
/// safe to add new language variants without modifying every existing collector.
///
/// The lifetime `'a` ties all borrowed AST data to the caller's arena or
/// allocation, ensuring it cannot be dropped while a collector is running.
pub enum AstContext<'a> {
    /// No AST available — the file exceeded the parse size threshold.
    ///
    /// Collectors that process oversized files (via
    /// [`FactCollector::oversized_file_filter`]) receive this variant. They
    /// should work from [`CollectorContext::source`] (raw text) only.
    None,

    /// An oxc-parsed TypeScript or JavaScript program.
    ///
    /// Use this variant when the file has been parsed by oxc. `is_tsx` is
    /// `true` when the file was parsed with the TSX grammar (i.e., it may
    /// contain JSX syntax).
    TypeScript {
        /// Root AST node produced by the oxc parser.
        program: &'a oxc_ast::ast::Program<'a>,
        /// Whether the file was parsed with the TSX (JSX-enabled) grammar.
        is_tsx: bool,
    },
    /// A tree-sitter-parsed Kotlin compilation unit.
    ///
    /// Use this variant when the file has been parsed by the Kotlin
    /// tree-sitter grammar. Existing TypeScript-only collectors should
    /// return `CollectorOutput::default()` for this variant.
    Kotlin {
        /// Immutable reference to the tree-sitter parse tree.
        tree: &'a tree_sitter::Tree,
    },
    /// A tree-sitter-parsed Rust source file.
    ///
    /// Use this variant when the file has been parsed by the Rust
    /// tree-sitter grammar. Existing TypeScript-only and Kotlin-only
    /// collectors should return `CollectorOutput::default()` for this
    /// variant.
    Rust {
        /// Immutable reference to the tree-sitter parse tree.
        tree: &'a tree_sitter::Tree,
    },
    /// A pre-parsed JSON data file.
    ///
    /// Use this variant when the file is a JSON data file (e.g. `package.json`,
    /// `jest.config.json`) that has been parsed with `serde_json`. Collectors
    /// that want to inspect structured configuration data register a
    /// [`FactCollector::data_file_filter`] and match on this variant.
    ///
    /// Source-language collectors (`TypeScript`, `Kotlin`, `Rust`) should
    /// return `CollectorOutput::default()` for this variant — they will not
    /// be called for data files in practice, but the exhaustive match guards
    /// against future refactoring mistakes.
    Json {
        /// Fully-parsed JSON document. Borrowed from the pipeline's temporary
        /// allocation so no cloning is required.
        value: &'a serde_json::Value,
    },
}

/// What level of AST access a collector requires.
///
/// The pipeline inspects all registered collectors' requirements and
/// selects the maximum parse level needed. If no collector requires
/// the full AST, a future optimisation can use a partial parse that
/// only extracts imports and exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AstRequirement {
    /// No AST needed — collector works from ParsedFile (imports/exports) only.
    None,
    /// Full AST required — collector walks the oxc Program tree.
    FullAst,
}

/// Describes which files a collector needs deep-parsed AST access for.
///
/// Collectors that return `None` from [`FactCollector::file_filter`] need AST
/// for all files of their declared languages — this is the backwards-compatible
/// default. A `FileFilter` lets a collector restrict deep parsing to a subset
/// of matching paths, allowing the pipeline to skip the expensive oxc re-parse
/// for files no collector actually needs.
#[derive(Debug, Clone)]
pub enum FileFilter {
    /// Match files whose root-relative path matches any of these glob patterns.
    ///
    /// Patterns follow standard glob syntax:
    /// - `*` matches any sequence of characters within a single path segment.
    /// - `**` matches any sequence of characters across path segments (recursive).
    /// - `?` matches a single character within a segment.
    ///
    /// Patterns are matched against the root-relative path with forward slashes.
    Glob(Vec<String>),
}

impl FileFilter {
    /// Returns `true` when `path` matches this filter.
    ///
    /// For [`FileFilter::Glob`], the path is matched against each pattern in
    /// order and returns `true` on the first match. Returns `false` when no
    /// pattern matches.
    pub fn matches(&self, path: &RootRelativePath) -> bool {
        match self {
            FileFilter::Glob(patterns) => {
                let path_str = path.as_str();
                patterns.iter().any(|pat| glob_match(pat, path_str))
            }
        }
    }
}

/// Matches `path` against a glob `pattern` using `*`, `**`, and `?` semantics.
///
/// This is a lightweight recursive matcher for root-relative paths
/// (forward-slash separated). It is intentionally minimal — we only support
/// the three standard glob meta-characters needed by `FileFilter::Glob`.
///
/// Rules:
/// - `**` in the pattern matches zero or more complete path segments.
/// - `*` matches zero or more characters within a single path segment (no `/`).
/// - `?` matches exactly one character (not `/`).
/// - All other characters match literally.
fn glob_match(pattern: &str, path: &str) -> bool {
    glob_match_bytes(pattern.as_bytes(), path.as_bytes())
}

/// Recursive byte-level glob matcher. Operates on byte slices to avoid UTF-8
/// indexing overhead; all meta-characters (`*`, `**`, `?`, `/`) are ASCII so
/// splitting on them is safe even in UTF-8 strings.
fn glob_match_bytes(pat: &[u8], path: &[u8]) -> bool {
    // Handle `**` — the recursive wildcard — before dispatching on the general
    // pattern first byte. It must be checked before the `*` arm to avoid the
    // double-star being consumed one byte at a time.
    if pat.starts_with(b"**") {
        // Consume the `**` token and an optional trailing `/` separator.
        let rest_pat = if pat.get(2) == Some(&b'/') {
            &pat[3..]
        } else {
            &pat[2..]
        };
        // Try matching `rest_pat` against `path` at the current position and
        // at every segment boundary thereafter (including after the last `/`).
        let mut remaining = path;
        loop {
            if glob_match_bytes(rest_pat, remaining) {
                return true;
            }
            // Advance past the next `/` to reach the next segment.
            match remaining.iter().position(|&b| b == b'/') {
                Some(pos) => remaining = &remaining[pos + 1..],
                // No more `/` — no further positions to try.
                None => return false,
            }
        }
    }

    match (pat.first(), path.first()) {
        // Both exhausted → full match.
        (None, None) => true,
        // Pattern exhausted but path remains → no match.
        (None, _) => false,
        // Path exhausted but pattern has non-`**` content → no match.
        (Some(_), None) => false,
        // `*` — single-segment wildcard: matches any chars except `/`.
        (Some(b'*'), _) => {
            let rest_pat = &pat[1..];
            // Try consuming zero or more non-`/` characters from `path`.
            let mut remaining = path;
            loop {
                if glob_match_bytes(rest_pat, remaining) {
                    return true;
                }
                match remaining.first() {
                    Some(&b'/') | None => return false,
                    _ => remaining = &remaining[1..],
                }
            }
        }
        // `?` — matches exactly one non-`/` character.
        (Some(b'?'), Some(c)) if *c != b'/' => glob_match_bytes(&pat[1..], &path[1..]),
        (Some(b'?'), _) => false,
        // Literal character — must match exactly.
        (Some(p), Some(c)) if p == c => glob_match_bytes(&pat[1..], &path[1..]),
        _ => false,
    }
}

/// A named pattern detector that extracts additional facts from source files.
///
/// Fact collectors run after the core parse (import/export/content-hash).
/// Each collector walks the oxc AST looking for specific patterns and produces
/// typed contributions that are merged into the `FileFact`.
///
/// Collectors are independent — they do not see each other's output.
/// Implement this trait to add a new extraction pattern without modifying
/// the core pipeline.
pub trait FactCollector: std::fmt::Debug + Send + Sync {
    /// Human-readable name for timing output and diagnostics.
    ///
    /// This name appears in CLI timing output (`factCollectors.items[].name`)
    /// and in diagnostic messages. Use a short PascalCase identifier such as
    /// `"TestCase"` or `"JestMock"`.
    fn name(&self) -> &str;

    /// Languages this collector applies to.
    ///
    /// The pipeline skips this collector for files whose language is not in
    /// the returned slice, avoiding unnecessary AST walks. Return a statically
    /// allocated slice (e.g. `&[Language::TypeScript, Language::JavaScript]`)
    /// to avoid heap allocation on every call.
    fn languages(&self) -> &[Language];

    /// Declare what parse level this collector needs.
    ///
    /// The pipeline checks all registered collectors via
    /// [`FactCollectorRegistry::max_ast_requirement`] and selects the
    /// highest level. If no collector requires the full AST, a future
    /// partial-parse optimisation can skip the full oxc parse entirely.
    fn ast_requirement(&self) -> AstRequirement;

    /// Optional file filter to restrict deep AST parsing to matching files.
    ///
    /// When this method returns `None` (the default), the collector requests
    /// deep AST parsing for **all** files whose language is in [`languages`].
    /// This is the backwards-compatible behaviour — existing collectors do not
    /// need to override this method.
    ///
    /// When this method returns `Some(filter)`, the pipeline calls
    /// [`FileFilter::matches`] for each file and only performs the expensive
    /// oxc re-parse when the path matches. Files that do not match are not
    /// passed to [`collect`].
    ///
    /// [`languages`]: FactCollector::languages
    /// [`collect`]: FactCollector::collect
    fn file_filter(&self) -> Option<&FileFilter> {
        None
    }

    /// Optional filter that opts this collector into JSON data file processing.
    ///
    /// This is a **separate mechanism** from [`file_filter`] and [`languages`].
    /// It targets structured data files (`.json`) rather than source files.
    /// When this method returns `Some(filter)`, the pipeline will:
    ///
    /// 1. Check [`FactCollectorRegistry::needs_data_file_parse`] for the path.
    /// 2. Read and parse the file as `serde_json::Value`.
    /// 3. Call [`collect`] with `AstContext::Json { value }`.
    ///
    /// Collectors that provide a `data_file_filter` do not need to declare
    /// any [`languages`] — the two mechanisms are orthogonal. A single
    /// collector may provide both (e.g. to extract data from both source
    /// files and their accompanying config files).
    ///
    /// The default implementation returns `None`, meaning the collector is
    /// never called for data files — this preserves backwards compatibility
    /// for all existing source-language collectors.
    ///
    /// [`file_filter`]: FactCollector::file_filter
    /// [`languages`]: FactCollector::languages
    /// [`collect`]: FactCollector::collect
    fn data_file_filter(&self) -> Option<&FileFilter> {
        None
    }

    /// Optional filter that opts this collector into processing oversized files.
    ///
    /// Files that exceed `MAX_PARSE_SIZE` are normally included as leaf nodes
    /// without running any collectors. When this method returns `Some(filter)`
    /// and the filter matches the file path, the collector's [`collect`] method
    /// is called even for oversized files — but with raw source content only
    /// (no AST). The [`AstContext`] will be [`AstContext::None`] and the
    /// `source` field on [`CollectorContext`] will contain the raw text.
    ///
    /// This mechanism exists for collectors like `GeneratedFileCollector` that
    /// only need the first few kilobytes of a file to extract a comment header,
    /// regardless of total file size.
    ///
    /// The default implementation returns `None`, meaning the collector is
    /// never called for oversized files — this preserves backwards compatibility
    /// for all existing collectors.
    ///
    /// [`collect`]: FactCollector::collect
    fn oversized_file_filter(&self) -> Option<&FileFilter> {
        None
    }

    /// Names of the annotation keys that this collector writes and that depend
    /// on other files.
    ///
    /// An uncommitted edit of a file with one of these annotations cannot reuse
    /// the cached graph, because the annotation reads other files, such as the
    /// configuration of a test runner. The default is an empty slice. A
    /// collector that writes such an annotation must return its key names.
    /// [`FactCollectorRegistry::cross_file_annotation_keys`] joins the names of
    /// all registered collectors.
    ///
    /// [`FactCollectorRegistry::cross_file_annotation_keys`]:
    ///     crate::custom::registry::FactCollectorRegistry::cross_file_annotation_keys
    fn writes_cross_file_annotations(&self) -> &[&'static str] {
        &[]
    }

    /// Whether this collector also reads a file that another file's annotation references.
    ///
    /// [`extract_referenced_file_fact`] runs a collector that returns `true`
    /// on a referenced file even when the path is outside its [`file_filter`].
    /// The default is `false`: the collector runs only on files that match its
    /// [`file_filter`], as in [`extract_file_fact`].
    ///
    /// [`extract_referenced_file_fact`]: crate::extract::extract_referenced_file_fact
    /// [`extract_file_fact`]: crate::extract::extract_file_fact
    /// [`file_filter`]: FactCollector::file_filter
    fn accepts_referenced_file(&self) -> bool {
        false
    }

    /// Extract facts from a single file's parsed AST.
    ///
    /// Receives read-only context containing the oxc `Program` AST, source
    /// text, and the import records already extracted by the core parse.
    /// Writes interned strings via `interner` and records non-fatal errors
    /// via `diagnostics`. Returns a [`CollectorOutput`] that the pipeline
    /// merges into the final `FileFact`.
    fn collect(
        &self,
        ctx: &CollectorContext<'_>,
        interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput;
}

/// Read-only context passed to each fact collector during a single file extraction.
///
/// Bundles all inputs a collector needs so the signature stays stable as the
/// pipeline evolves: adding a new field here does not change every collector's
/// `collect` signature. The `ast` field holds the language-specific parse tree
/// for the file; collectors that only understand one language should match on
/// the appropriate [`AstContext`] variant and return
/// `CollectorOutput::default()` for all other variants.
pub struct CollectorContext<'a> {
    /// Language-specific AST for the file being analysed.
    ///
    /// Matches one of the [`AstContext`] variants. TypeScript collectors
    /// should destructure `AstContext::TypeScript { program, is_tsx }`.
    /// Kotlin collectors should destructure `AstContext::Kotlin { tree }`.
    /// Rust collectors should destructure `AstContext::Rust { tree }`.
    /// Any other variant should return `CollectorOutput::default()`.
    pub ast: AstContext<'a>,

    /// The file's raw source content as a UTF-8 string.
    ///
    /// Useful for extracting text that is not modelled directly by AST nodes
    /// (e.g. template literal content or raw string values).
    pub source: &'a str,

    /// Root-relative path to the file being analysed.
    ///
    /// Use this for diagnostic messages and as a key in per-file lookups.
    pub path: &'a RootRelativePath,

    /// Pre-interned identifier for this file.
    ///
    /// Pass this through to any records that require a `FileId` so they can
    /// be linked back to the correct file in the graph.
    pub file_id: FileId,

    /// Import records already extracted by the core parse.
    ///
    /// The `TestCaseCollector` uses this to determine which identifiers
    /// referenced inside a test callback are imported symbols, enabling
    /// symbol-level change detection.
    pub imports: &'a [ImportRecord],
}

/// What a collector wants to do with a given module specifier.
///
/// Used as the value in [`CollectorOutput::import_actions`]. A collector adds
/// edges and cannot remove or redirect a static import that TypeScript
/// resolves, so this enum has no removal variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportAction {
    /// Add an extra dependency edge for this specifier.
    ///
    /// The specifier is appended to `ParsedFile.imports` with
    /// `is_dynamic = true` so the graph builder treats it as a real import.
    /// Used by collectors that discover runtime dependencies invisible to the
    /// static parser (e.g. `require()`, `React.lazy`, `jest.requireActual`).
    Add {
        /// Source span of the call expression that triggered this action.
        span: Span,
    },
}

/// Output produced by a single collector invocation for one file.
///
/// The pipeline merges all collectors' outputs by combining `import_actions`
/// maps and merging annotation bags. An empty `CollectorOutput`
/// is valid and common — a collector returns it when its pattern is not
/// present in the file.
#[derive(Debug, Default)]
pub struct CollectorOutput {
    /// Per-specifier actions discovered by this collector.
    ///
    /// Each entry maps a module specifier to an [`ImportAction`] that tells
    /// the pipeline how to extend the file's import list before edges are
    /// created. [`ImportAction::Add`] appends a dynamic import.
    pub import_actions: HashMap<ModuleSpecifier, ImportAction>,
    /// Typed key-value metadata contributed by this collector.
    ///
    /// Merged into the `FileFact.annotations` bag after all collectors
    /// have run. Each collector should use a unique key to avoid conflicts.
    pub annotations: Annotations,
}
