//! Language-agnostic parser abstraction for the soll import-graph pipeline.
//!
//! `LanguageParser` is the extension point that allows new language parsers
//! (e.g. Kotlin, Java) to plug into the graph-construction pipeline without
//! modifying the core graph crate. The graph crate calls `parse` on a
//! `&dyn LanguageParser` for each file and receives a uniform `ParsedFile`.
//!
//! `TypeScriptParser` is the built-in implementation that wraps the existing
//! `parse_typescript` function. It handles `.ts`, `.tsx`, `.js`, and `.jsx`
//! files and derives the correct `is_tsx` / `is_dts` flags from the path.

use soll_core::category::Language;
use soll_core::path::RootRelativePath;
use soll_core::{DiagnosticBag, FileId, Interner};

use crate::ts_parser::parse_typescript;
use crate::types::ParsedFile;

/// A language-specific parser that converts source text into a [`ParsedFile`].
///
/// Implement this trait to add support for a new language (e.g. Kotlin, Java).
/// The graph crate dispatches to the correct parser based on the file extension,
/// using [`languages`](Self::languages) to determine which files a parser handles.
///
/// Implementations must be `Send + Sync` so they can be shared across threads
/// during parallel graph construction, and `Debug` so they can be logged.
pub trait LanguageParser: std::fmt::Debug + Send + Sync {
    /// Returns the set of languages this parser handles.
    ///
    /// The graph crate uses this to route files to the correct parser.
    /// A parser may handle multiple languages (e.g. TypeScript and JavaScript
    /// share the same grammar family and the same `TypeScriptParser`).
    fn languages(&self) -> &[Language];

    /// Parses `source` text for the file at `path` and returns a [`ParsedFile`].
    ///
    /// - `source` — the raw UTF-8 source code to parse.
    /// - `path` — root-relative path used to derive language-specific flags
    ///   (e.g. `.tsx` → JSX grammar, `.d.ts` → ambient mode).
    /// - `file_id` — opaque identifier; propagated verbatim into the returned
    ///   `ParsedFile` so the graph can correlate results.
    /// - `interner` — shared string interner; all specifiers and symbol names
    ///   must be interned here for O(1) comparison downstream.
    /// - `diagnostics` — sink for non-fatal parse errors; the function always
    ///   returns a best-effort result even when errors are recorded.
    fn parse(
        &self,
        source: &str,
        path: &RootRelativePath,
        file_id: FileId,
        interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> ParsedFile;
}

/// The built-in TypeScript/JavaScript parser.
///
/// Wraps [`parse_typescript`] and derives the `is_tsx` and `is_dts` flags from
/// the file extension so callers do not have to perform that logic themselves.
///
/// Handles `.ts`, `.tsx`, `.js`, and `.jsx` files and the module variants
/// `.mts`, `.cts`, `.mjs`, and `.cjs`. All of them map to the same
/// oxc-based grammar family; the only distinction is whether JSX syntax is
/// enabled (`is_tsx`) and whether the file is an ambient declaration (`is_dts`).
#[derive(Debug)]
pub struct TypeScriptParser;

impl TypeScriptParser {
    /// Creates a new `TypeScriptParser`.
    ///
    /// The parser is stateless; creating multiple instances is cheap and safe.
    pub fn new() -> Self {
        Self
    }
}

impl Default for TypeScriptParser {
    /// Creates a default `TypeScriptParser`.
    ///
    /// Equivalent to [`TypeScriptParser::new`]; provided so the struct can be
    /// used in contexts that require `Default` (e.g. `#[derive(Default)]` on
    /// containing types).
    fn default() -> Self {
        Self::new()
    }
}

/// The languages handled by `TypeScriptParser`.
///
/// Stored as a static slice so `languages()` can return a `&[Language]`
/// without any allocation.
static TYPESCRIPT_LANGUAGES: &[Language] = &[
    Language::TypeScript,
    Language::TypeScriptReact,
    Language::JavaScript,
    Language::JavaScriptReact,
];

impl LanguageParser for TypeScriptParser {
    fn languages(&self) -> &[Language] {
        TYPESCRIPT_LANGUAGES
    }

    /// Parses TypeScript or JavaScript source, deriving parser flags from `path`.
    ///
    /// - Files ending with `.tsx` or `.jsx` enable JSX grammar (`is_tsx = true`).
    /// - Files ending with `.d.ts`, `.d.mts`, or `.d.cts` enable ambient declaration
    ///   mode (`is_dts = true`).
    /// - All other files use plain TypeScript mode.
    fn parse(
        &self,
        source: &str,
        path: &RootRelativePath,
        file_id: FileId,
        interner: &mut Interner,
        diagnostics: &mut DiagnosticBag,
    ) -> ParsedFile {
        let s = path.as_str();
        let is_tsx = s.ends_with(".tsx") || s.ends_with(".jsx");
        let is_dts = s.ends_with(".d.ts") || s.ends_with(".d.mts") || s.ends_with(".d.cts");

        parse_typescript(source, file_id, is_tsx, is_dts, interner, diagnostics)
    }
}
