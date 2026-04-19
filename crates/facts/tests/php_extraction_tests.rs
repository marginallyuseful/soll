//! Integration tests for PHP file fact extraction.
//!
//! Verifies that `extract_file_fact` correctly handles `.php` source files:
//! classifies them as `Language::Php`, extracts `use` import records via the
//! lightweight `PhpParser`, runs `PhpExportCollector` when a deep-parse is
//! needed, and handles the same edge cases (oversized, non-PHP files) as the
//! TypeScript path.

use std::path::Path;

use soll_core::category::{FileCategory, Language};
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;

/// Builds a `FileId` by interning the given path string.
fn make_file_id(path: &str, interner: &mut Interner) -> FileId {
    FileId::new(interner.intern(path))
}

/// Minimal PHP source with a namespace and two `use` imports.
const PHP_SRC: &str = r#"<?php
namespace App\Http\Controllers;

use App\Models\User;
use Illuminate\Http\Request;

class UserController
{
    public function index(Request $request): array
    {
        return User::all()->toArray();
    }
}
"#;

#[test]
fn php_file_produces_file_fact() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/UserController.php");
    fs.add_file("/project/src/UserController.php", PHP_SRC);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/UserController.php", &mut interner);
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

    assert!(
        fact.is_some(),
        "expected Some for a valid .php file; diagnostics: {:?}",
        diagnostics.diagnostics()
    );
    let fact = fact.unwrap();
    assert_eq!(fact.category, FileCategory::Source(Language::Php));
    assert_eq!(fact.path.as_str(), "src/UserController.php");
    assert!(
        diagnostics.is_empty(),
        "expected no diagnostics; got: {:?}",
        diagnostics.diagnostics()
    );
}

#[test]
fn non_php_file_returns_none() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/README.txt");
    fs.add_file("/project/README.txt", "Just a text file.");

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/README.txt", &mut interner);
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

    assert!(fact.is_none(), "expected None for a .txt file");
    assert!(diagnostics.is_empty());
}

#[test]
fn php_imports_extracted_from_use_statements() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/UserController.php");
    fs.add_file("/project/src/UserController.php", PHP_SRC);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/UserController.php", &mut interner);
    let registry = FactCollectorRegistry::new();

    let fact = extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    )
    .expect("expected Some for valid PHP file");

    // Should have extracted the two `use` imports.
    assert_eq!(
        fact.parsed.imports.len(),
        2,
        "expected 2 imports from use statements; got: {:?}",
        fact.parsed
            .imports
            .iter()
            .map(|i| interner.resolve(i.specifier.0))
            .collect::<Vec<_>>()
    );

    let specifiers: Vec<&str> = fact
        .parsed
        .imports
        .iter()
        .map(|i| interner.resolve(i.specifier.0))
        .collect();

    assert!(
        specifiers.contains(&"App\\Models\\User"),
        "expected App\\Models\\User import; got: {:?}",
        specifiers
    );
    assert!(
        specifiers.contains(&"Illuminate\\Http\\Request"),
        "expected Illuminate\\Http\\Request import; got: {:?}",
        specifiers
    );
}

#[test]
fn oversized_php_file_returns_fact_with_hash_and_diagnostic() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/vendor/huge.php");
    // Content exceeding 100 KiB threshold.
    let content = "x".repeat(101 * 1024);
    fs.add_file("/project/vendor/huge.php", &content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/vendor/huge.php", &mut interner);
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

    // Oversized PHP files are now included as leaf nodes with a content hash
    // for change detection, not excluded entirely.
    assert!(
        fact.is_some(),
        "expected Some for oversized PHP file — must be included for change detection"
    );
    assert!(
        fact.unwrap().parsed.imports.is_empty(),
        "oversized PHP file must have no imports (not parsed)"
    );
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics.diagnostics()[0].code, ErrorCode::OversizedFile);
    assert!(
        diagnostics.diagnostics()[0]
            .message
            .contains("without parsing"),
        "diagnostic should indicate the file was included without parsing"
    );
}

#[test]
fn php_file_with_no_imports_returns_empty_imports() {
    let src = "<?php\n\necho 'Hello, World!';\n";
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/hello.php");
    fs.add_file("/project/src/hello.php", src);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/hello.php", &mut interner);
    let registry = FactCollectorRegistry::new();

    let fact = extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    )
    .expect("expected Some for valid PHP file with no imports");

    assert_eq!(
        fact.parsed.imports.len(),
        0,
        "expected 0 imports for file with no use statements"
    );
    assert!(diagnostics.is_empty());
}

#[test]
fn php_collectors_run_with_default_registry() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/UserController.php");
    fs.add_file("/project/src/UserController.php", PHP_SRC);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/UserController.php", &mut interner);
    // Use the default registry which includes PhpExportCollector.
    let registry = FactCollectorRegistry::new().with_defaults();

    let fact = extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    )
    .expect("expected Some for valid PHP file");

    // The PhpExportCollector should have added a `php.declarations` annotation.
    let has_php_annotation = fact
        .annotations
        .raw_entries()
        .iter()
        .any(|a| a.key == "php.declarations");

    assert!(
        has_php_annotation,
        "expected php.declarations annotation from PhpExportCollector; annotations: {:?}",
        fact.annotations
            .raw_entries()
            .iter()
            .map(|a| &a.key)
            .collect::<Vec<_>>()
    );
}
