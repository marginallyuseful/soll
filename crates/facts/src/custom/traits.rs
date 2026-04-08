//! Core trait and supporting types for the fact collector plugin system.
//!
//! This module defines the contract that all fact collectors implement.
//! Collectors are named, language-scoped pattern detectors that walk the oxc
//! AST after the core parse and contribute additional facts to the pipeline.

use std::collections::HashMap;

use filescope_core::annotations::Annotations;
use filescope_core::{
    category::Language, DiagnosticBag, FileId, Interner, ModuleSpecifier, RootRelativePath, Span,
};
use filescope_parser::types::ImportRecord;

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
/// Used as the value in [`CollectorOutput::import_actions`] to express
/// whether a specifier should be added as an extra dependency or removed
/// from the file's static imports before edges are created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportAction {
    /// Add an extra dependency edge for this specifier.
    ///
    /// The specifier is appended to `ParsedFile.dynamic_imports` so the
    /// graph builder treats it as a real import. Used by collectors that
    /// discover runtime dependencies invisible to the static parser
    /// (e.g. `require()`, `React.lazy`, `jest.requireActual`).
    Add {
        /// Source span of the call expression that triggered this action.
        span: Span,
    },

    /// Remove any static import matching this specifier before edge creation.
    ///
    /// Used when a test framework mocks a module, severing the real
    /// dependency. The pipeline subtracts these from `ParsedFile.imports`
    /// so edges are never created for mocked specifiers.
    Remove,
}

/// Output produced by a single collector invocation for one file.
///
/// The pipeline merges all collectors' outputs by combining `import_actions`
/// maps (with [`ImportAction::Remove`] taking precedence over
/// [`ImportAction::Add`] when the same specifier appears in multiple
/// collectors) and merging annotation bags. An empty `CollectorOutput`
/// is valid and common — a collector returns it when its pattern is not
/// present in the file.
#[derive(Debug, Default)]
pub struct CollectorOutput {
    /// Per-specifier actions discovered by this collector.
    ///
    /// Each entry maps a module specifier to an [`ImportAction`] that tells
    /// the pipeline how to modify the file's import list before edges are
    /// created. [`ImportAction::Add`] appends a dynamic import;
    /// [`ImportAction::Remove`] subtracts a static import.
    pub import_actions: HashMap<ModuleSpecifier, ImportAction>,
    /// Typed key-value metadata contributed by this collector.
    ///
    /// Merged into the `FileFact.annotations` bag after all collectors
    /// have run. Each collector should use a unique key to avoid conflicts.
    pub annotations: Annotations,
}
