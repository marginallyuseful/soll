//! Tests verifying that diagnostics produced during parsing carry the
//! originating root-relative file path.
//!
//! The parser operates on a raw source string and cannot know the file system
//! location of that source. `extract_file_fact` is responsible for attaching
//! the path after parsing. These tests exercise that annotation.

use std::path::Path;

use filescope_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs};
use filescope_facts::custom::registry::FactCollectorRegistry;
use filescope_facts::extract::extract_file_fact;

/// Interns `path` and returns the resulting [`FileId`].
fn make_file_id(path: &str, interner: &mut Interner) -> FileId {
    FileId::new(interner.intern(path))
}

/// A TypeScript source string that tree-sitter reports as containing a parse
/// error. Using an unclosed block is a reliable way to trigger an ERROR node.
const SYNTAX_ERROR_SRC: &str = "import { foo } from './utils';\n{{{{";

#[test]
fn extract_diagnostic_parse_error_carries_root_relative_file_path() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/broken.ts");
    fs.add_file("/project/src/broken.ts", SYNTAX_ERROR_SRC);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/broken.ts", &mut interner);
    let registry = FactCollectorRegistry::new();

    // extract_file_fact should return Some (parse errors are non-fatal) and
    // push at least one diagnostic whose `file` field is the root-relative path.
    let fact = extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    );

    assert!(
        fact.is_some(),
        "expected Some even for a file with syntax errors (parse errors are non-fatal)"
    );
    assert!(
        !diagnostics.is_empty(),
        "expected at least one diagnostic for a file with syntax errors"
    );
    for diag in diagnostics.diagnostics() {
        assert_eq!(
            diag.code,
            ErrorCode::ParseError,
            "diagnostic code should be ParseError"
        );
        assert_eq!(
            diag.file.as_deref(),
            Some("src/broken.ts"),
            "diagnostic should carry the root-relative file path"
        );
    }
}

#[test]
fn extract_diagnostic_valid_file_produces_no_diagnostics() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/index.ts");
    let src = "import { bar } from './bar';\nexport const x = 1;";
    fs.add_file("/project/src/index.ts", src);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/index.ts", &mut interner);
    let registry = FactCollectorRegistry::new();

    let fact = extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    );

    assert!(fact.is_some(), "expected Some for a valid .ts file");
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics for a valid file; got: {:?}",
        diagnostics.diagnostics()
    );
}
