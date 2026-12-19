//! Integration tests for single-file fact extraction.
//!
//! Verifies that `extract_file_fact` correctly classifies files by language,
//! computes content hashes, parses imports, and handles error cases (missing file,
//! file outside root). All tests use `MemoryFs` to avoid disk I/O.

use std::path::Path;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::category::{FileCategory, Language};
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs};

/// Typed annotation key for the oversized file test collector.
const OVERSIZED_TEST: AnnotationKey<String> = AnnotationKey::new("oversized_test", TypeTag::String);
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::custom::traits::{
    AstRequirement, CollectorContext, CollectorOutput, FactCollector, FileFilter,
};
use soll_facts::extract::extract_file_fact;
use soll_facts::types::ContentHash;

/// Smallest size in bytes at which a JavaScript or TypeScript file is no longer parsed.
const OVERSIZED_TYPESCRIPT_BYTES: usize = 2 * 1024 * 1024 + 1;

/// Builds a `FileId` by interning the given path string.
fn make_file_id(path: &str, interner: &mut Interner) -> FileId {
    FileId::new(interner.intern(path))
}

#[test]
fn extract_ts_file_returns_some_with_correct_category_hash_and_imports() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/index.ts");
    let src = "import { foo } from './utils';";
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
    let fact = fact.unwrap();

    assert_eq!(fact.category, FileCategory::Source(Language::TypeScript));
    assert_eq!(fact.content_hash, ContentHash::from_bytes(src.as_bytes()));
    assert_eq!(fact.path.as_str(), "src/index.ts");
    assert_eq!(fact.parsed.imports.len(), 1);
    assert!(diagnostics.is_empty());
}

#[test]
fn extract_tsx_file_returns_some_with_tsx_language() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/App.tsx");
    let src = "export default function App() { return <div />; }";
    fs.add_file("/project/src/App.tsx", src);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/App.tsx", &mut interner);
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

    assert!(fact.is_some(), "expected Some for a valid .tsx file");
    assert_eq!(
        fact.unwrap().category,
        FileCategory::Source(Language::TypeScriptReact)
    );
}

#[test]
fn extract_json_file_returns_none() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/package.json");
    fs.add_file("/project/package.json", r#"{"name":"test"}"#);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/package.json", &mut interner);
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

    assert!(fact.is_none(), "expected None for .json file");
    assert!(diagnostics.is_empty());
}

#[test]
fn extract_file_not_under_root_returns_none() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/other/src/index.ts");
    fs.add_file("/other/src/index.ts", "export const x = 1;");

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/other/src/index.ts", &mut interner);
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

    assert!(fact.is_none(), "expected None when file is outside root");
}

#[test]
fn extract_nonexistent_file_returns_none_with_diagnostic() {
    let fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/missing.ts");

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/missing.ts", &mut interner);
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

    assert!(fact.is_none(), "expected None for nonexistent file");
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics.diagnostics()[0].code, ErrorCode::IoError);
}

#[test]
fn extract_js_file_returns_some_with_javascript_language() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/utils.js");
    let src = "export function add(a, b) { return a + b; }";
    fs.add_file("/project/src/utils.js", src);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/utils.js", &mut interner);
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

    assert!(fact.is_some(), "expected Some for a valid .js file");
    assert_eq!(
        fact.unwrap().category,
        FileCategory::Source(Language::JavaScript)
    );
}

#[test]
fn extract_oversized_file_returns_fact_with_diagnostic() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/dist/bundle.js");
    let content = "x".repeat(OVERSIZED_TYPESCRIPT_BYTES);
    fs.add_file("/project/dist/bundle.js", &content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/dist/bundle.js", &mut interner);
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

    // Oversized files are now included with a content hash for change detection.
    assert!(
        fact.is_some(),
        "expected Some for oversized file — must be included for change detection"
    );
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics.diagnostics()[0].code, ErrorCode::OversizedFile);
    assert!(
        diagnostics.diagnostics()[0].message.contains("included"),
        "diagnostic message should say 'included' not 'skipped'"
    );
    assert!(diagnostics.diagnostics()[0]
        .message
        .contains("without parsing"));
}

#[test]
fn extract_oversized_file_returns_fact_with_hash_only() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/dist/index.js");
    // Create a large bundle that exceeds the parse threshold.
    let content = "var x = 1;\n".repeat(200 * 1024); // ~2.2 MiB
    fs.add_file("/project/dist/index.js", &content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/dist/index.js", &mut interner);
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
    .expect("expected Some for oversized file");

    // The fact must have a populated content hash for change detection.
    assert_ne!(
        fact.content_hash,
        ContentHash::from_bytes(&[]),
        "content hash must be populated from the file bytes"
    );
    // The hash must match what we'd compute directly.
    assert_eq!(
        fact.content_hash,
        ContentHash::from_bytes(content.as_bytes()),
        "content hash must match direct computation from file bytes"
    );

    // Imports and exports must be empty — the file is not parsed.
    assert!(
        fact.parsed.imports.is_empty(),
        "oversized file fact must have no imports"
    );
    assert!(
        fact.parsed.exports.is_empty(),
        "oversized file fact must have no exports"
    );
    assert!(
        !fact.parsed.imports.iter().any(|i| i.is_dynamic),
        "oversized file fact must have no dynamic imports"
    );
}

#[test]
fn extract_file_just_under_threshold_returns_some() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/src/big.ts");
    // Content at exactly 50 KiB — should still be parsed.
    let content = "x".repeat(100 * 1024);
    fs.add_file("/project/src/big.ts", &content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/src/big.ts", &mut interner);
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
        "expected Some for file at exactly the threshold"
    );
    assert!(diagnostics.is_empty());
}

// ── oversized_file_filter mechanism ─────────────────────────────────────────

/// A test collector that uses `oversized_file_filter` to opt into processing
/// large files. Writes a fixed annotation to prove that `collect()` was called.
#[derive(Debug)]
struct OversizedTestCollector {
    /// Glob filter that matches specific dist paths.
    filter: FileFilter,
}

impl OversizedTestCollector {
    fn new(patterns: Vec<String>) -> Self {
        Self {
            filter: FileFilter::Glob(patterns),
        }
    }
}

impl FactCollector for OversizedTestCollector {
    fn name(&self) -> &str {
        "OversizedTest"
    }

    fn languages(&self) -> &[Language] {
        &[]
    }

    fn ast_requirement(&self) -> AstRequirement {
        AstRequirement::None
    }

    fn oversized_file_filter(&self) -> Option<&FileFilter> {
        Some(&self.filter)
    }

    fn collect(
        &self,
        _ctx: &CollectorContext<'_>,
        _interner: &mut Interner,
        _diagnostics: &mut DiagnosticBag,
    ) -> CollectorOutput {
        let mut output = CollectorOutput::default();
        output
            .annotations
            .set(&OVERSIZED_TEST, &"collected".to_owned());
        output
    }
}

#[test]
fn oversized_file_runs_collector_with_matching_filter() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/dist/bundle.js");
    // Create content exceeding the 100 KiB parse threshold.
    let content = "x".repeat(101 * 1024);
    fs.add_file("/project/dist/bundle.js", &content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/dist/bundle.js", &mut interner);

    let registry = FactCollectorRegistry::new().add(OversizedTestCollector::new(vec![
        "dist/bundle.js".to_string(),
    ]));

    let fact = extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    )
    .expect("expected Some for oversized file with matching collector");

    // The collector should have been called and written its annotation.
    let value: Option<String> = fact.annotations.get(&OVERSIZED_TEST);
    assert_eq!(
        value.as_deref(),
        Some("collected"),
        "collector with matching oversized_file_filter should have run"
    );
}

#[test]
fn oversized_file_does_not_run_collector_with_non_matching_filter() {
    let mut fs = MemoryFs::new();
    let root = Path::new("/project");
    let file_path = Path::new("/project/dist/bundle.js");
    let content = "x".repeat(101 * 1024);
    fs.add_file("/project/dist/bundle.js", &content);

    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("/project/dist/bundle.js", &mut interner);

    // Register a collector that matches a different path.
    let registry = FactCollectorRegistry::new().add(OversizedTestCollector::new(vec![
        "other/path.js".to_string(),
    ]));

    let fact = extract_file_fact(
        file_path,
        root,
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    )
    .expect("expected Some for oversized file");

    // The collector should NOT have been called.
    let value: Option<String> = fact.annotations.get(&OVERSIZED_TEST);
    assert!(
        value.is_none(),
        "collector with non-matching oversized_file_filter should not run"
    );
}

#[test]
fn extract_added_imports_keep_the_source_order() {
    let specifiers: Vec<String> = (0..24)
        .map(|position| format!("./chunk-{}", (position * 7) % 24))
        .collect();
    let source: String = specifiers
        .iter()
        .enumerate()
        .map(|(position, specifier)| {
            format!("export const load{position} = () => import(\"{specifier}\");\n")
        })
        .collect();
    let mut fs = MemoryFs::new();
    fs.add_file("/project/src/routes.ts", &source);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = make_file_id("src/routes.ts", &mut interner);
    let registry = FactCollectorRegistry::new().with_defaults();

    let fact = extract_file_fact(
        Path::new("/project/src/routes.ts"),
        Path::new("/project"),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    )
    .expect("a fact");

    let added: Vec<String> = fact
        .parsed
        .imports
        .iter()
        .filter(|import| import.is_dynamic)
        .map(|import| interner.resolve(import.specifier.0).to_string())
        .collect();
    assert_eq!(added, specifiers);
}
