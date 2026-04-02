//! Shared helper for parsing a single file from a [`RepoFixture`].
//!
//! Used by the parser-pattern integration tests to parse individual files
//! and inspect their import/export/test-case records without building a
//! full graph.

use filescope_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use filescope_facts::custom::test_case::TestCaseCollector;
use filescope_facts::custom::traits::{CollectorContext, FactCollector};
use filescope_parser::{parse_typescript, ParsedFile};
use oxc_allocator::Allocator;
use oxc_parser::Parser;
use oxc_span::SourceType;

use crate::harness::RepoFixture;

/// The result of parsing a single fixture file.
///
/// Bundles the [`ParsedFile`] together with the [`Interner`] and
/// [`DiagnosticBag`] that were used during parsing, so callers can
/// resolve interned strings and inspect diagnostics.
pub struct FixtureParse {
    /// The parsed imports, exports, dynamic imports, and test cases.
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
    let mut parsed = parse_typescript(
        &source,
        file_id,
        is_tsx,
        false,
        &mut interner,
        &mut diagnostics,
    );

    // Run TestCaseCollector to populate test_cases (parse_typescript no
    // longer extracts them — they're now a collector responsibility).
    let allocator = Allocator::default();
    let source_type = if is_tsx {
        SourceType::tsx()
    } else {
        SourceType::ts().with_module(true)
    };
    let parser_ret = Parser::new(&allocator, &source, source_type).parse();
    let rel_path = RootRelativePath::new(rel_path);
    let ctx = CollectorContext {
        program: &parser_ret.program,
        source: &source,
        path: &rel_path,
        file_id,
        is_tsx,
        imports: &parsed.imports,
    };
    let output = TestCaseCollector::new().collect(&ctx, &mut interner, &mut diagnostics);
    parsed.test_cases = output.test_cases;

    FixtureParse {
        parsed,
        interner,
        diagnostics,
    }
}
