use std::path::Path;

use soll_core::annotations::{AnnotationKey, TypeTag};
use soll_core::{DiagnosticBag, ErrorCode, FileId, Interner, MemoryFs};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::extract::extract_file_fact;
use soll_facts::types::FileFact;

const RUST_OVERSIZED_KEY: AnnotationKey<bool> = AnnotationKey::new("rust.oversized", TypeTag::Bool);

const PARSE_LIMIT_BYTES: usize = 2 * 1024 * 1024;

fn source_of_size(size: usize) -> String {
    let head = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn only_test() {}\n}\n// ";
    format!("{head}{}\n", "x".repeat(size - head.len() - 1))
}

fn extract(path: &str, content: &str) -> (Option<FileFact>, DiagnosticBag) {
    let mut fs = MemoryFs::new();
    fs.add_file(&format!("/project/{path}"), content);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern(path));
    let fact = extract_file_fact(
        Path::new(&format!("/project/{path}")),
        Path::new("/project"),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &FactCollectorRegistry::new(),
    );
    (fact, diagnostics)
}

#[test]
fn rust_file_above_the_parse_limit_is_marked_oversized_and_reported() {
    let content = source_of_size(PARSE_LIMIT_BYTES + 1);
    assert_eq!(content.len(), PARSE_LIMIT_BYTES + 1);

    let (fact, diagnostics) = extract("src/big.rs", &content);

    let fact = fact.expect("a fact for the oversized file");
    assert_eq!(fact.annotations.get(&RUST_OVERSIZED_KEY), Some(true));
    assert!(diagnostics
        .diagnostics()
        .iter()
        .any(|d| d.code == ErrorCode::OversizedFile));
}

#[test]
fn rust_file_at_the_parse_limit_is_parsed_and_not_marked() {
    let content = source_of_size(PARSE_LIMIT_BYTES);
    assert_eq!(content.len(), PARSE_LIMIT_BYTES);

    let (fact, diagnostics) = extract("src/edge.rs", &content);

    let fact = fact.expect("a fact for the file");
    assert_eq!(fact.annotations.get(&RUST_OVERSIZED_KEY), None);
    assert!(diagnostics.is_empty());
}
