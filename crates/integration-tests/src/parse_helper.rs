//! Shared helper for parsing a single file from a [`RepoFixture`].
//!
//! Used by the parser-pattern integration tests to parse individual files
//! and inspect their import/export records without building a full graph.

use filescope_core::{DiagnosticBag, FileId, Interner};
use filescope_parser::{parse_typescript, ParsedFile};

use crate::harness::RepoFixture;

/// The result of parsing a single fixture file.
///
/// Bundles the [`ParsedFile`] together with the [`Interner`] and
/// [`DiagnosticBag`] that were used during parsing, so callers can
/// resolve interned strings and inspect diagnostics.
pub struct FixtureParse {
    /// The parsed imports, exports, and dynamic imports.
    pub parsed: ParsedFile,
    /// The string interner populated during parsing.
    pub interner: Interner,
    /// Any diagnostics (e.g. parse errors) emitted during parsing.
    pub diagnostics: DiagnosticBag,
}

/// Parses a single file from a [`RepoFixture`] at the given relative path.
///
/// Reads the file contents from `fixture.root.join(rel_path)`, then runs
/// [`parse_typescript`] over it. Returns a [`FixtureParse`] containing the
/// parsed result, interner, and diagnostics.
///
/// # Panics
///
/// Panics if the file does not exist. The panic message includes a hint
/// that the pinned commit may be stale or the file path may be wrong.
pub fn parse_fixture_file(fixture: &RepoFixture, rel_path: &str) -> FixtureParse {
    let abs_path = fixture.root.join(rel_path);
    let source = std::fs::read_to_string(&abs_path).unwrap_or_else(|e| {
        panic!(
            "[{}] failed to read '{rel_path}': {e}\n\
             hint: the pinned commit may be stale, or the file path may be wrong.\n\
             full path: {}",
            fixture.name,
            abs_path.display()
        )
    });

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern(&abs_path.to_string_lossy()));

    let is_tsx = abs_path.extension().is_some_and(|ext| ext == "tsx");
    let parsed = parse_typescript(
        &source,
        file_id,
        is_tsx,
        false,
        &mut interner,
        &mut diagnostics,
    );

    FixtureParse {
        parsed,
        interner,
        diagnostics,
    }
}
