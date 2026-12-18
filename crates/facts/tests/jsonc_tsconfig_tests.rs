use std::path::Path;

use soll_core::{DiagnosticBag, FileId, Interner, MemoryFs};
use soll_facts::custom::registry::FactCollectorRegistry;
use soll_facts::custom::tsconfig_dep::TsconfigDepCollector;
use soll_facts::extract::extract_file_fact;

const JSONC_TSCONFIG: &str = r#"{
  "compilerOptions": {
    // line comment
    "target": "es2022",
    /* block comment */
    "outDir": "//not-a-comment/*nor-this*/",
    "lib": ["es2022", "dom",],
  },
}
"#;

fn extract(path: &str, content: &str) -> (bool, Vec<String>) {
    let mut fs = MemoryFs::new();
    fs.add_file(path, content);
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern(path));
    let registry = FactCollectorRegistry::new().add(TsconfigDepCollector::new());
    let fact = extract_file_fact(
        Path::new(path),
        Path::new("/project"),
        file_id,
        &mut interner,
        &fs,
        &mut diagnostics,
        &registry,
    );
    let messages = diagnostics
        .diagnostics()
        .iter()
        .map(|d| d.message.clone())
        .collect::<Vec<_>>();
    (fact.is_some(), messages)
}

#[test]
fn tsconfig_with_comments_and_trailing_commas_is_in_the_graph() {
    let (in_graph, messages) = extract("/project/tsconfig.json", JSONC_TSCONFIG);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
    assert!(in_graph);
}

#[test]
fn variant_tsconfig_with_comments_is_in_the_graph() {
    let (in_graph, messages) = extract("/project/tsconfig.build.json", JSONC_TSCONFIG);
    assert!(messages.is_empty(), "unexpected diagnostics: {messages:?}");
    assert!(in_graph);
}

#[test]
fn malformed_tsconfig_still_reports_a_parse_diagnostic() {
    let (in_graph, messages) = extract("/project/tsconfig.json", "{ \"a\": ");
    assert!(!in_graph);
    assert!(messages.iter().any(|m| m.contains("cannot parse JSON")));
}
