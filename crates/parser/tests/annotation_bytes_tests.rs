use soll_core::annotations::Annotation;
use soll_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use soll_parser::traits::LanguageParser;
use soll_parser::{GitHubActionsParser, RustParser};

fn annotation_bytes(
    parser: &dyn LanguageParser,
    path: &str,
    source: &str,
) -> Vec<(String, Vec<u8>)> {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let path = RootRelativePath::new(path.to_string());
    let file_id = FileId::from_root_relative(&path, &mut interner);
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    parsed
        .annotations
        .raw_entries()
        .iter()
        .map(|Annotation { key, value }| (key.clone(), value.clone()))
        .collect()
}

fn workflow(jobs: usize) -> String {
    let mut yaml = String::from("on: push\njobs:\n");
    for i in 0..jobs {
        yaml.push_str(&format!("  job{i:02}:\n    runs-on: ubuntu-latest\n"));
        if i > 0 {
            yaml.push_str(&format!("    needs: job{:02}\n", i - 1));
        }
        yaml.push_str("    steps:\n      - uses: actions/checkout@v4\n");
    }
    yaml
}

fn rust_modules(count: usize) -> String {
    (0..count)
        .map(|i| format!("#[cfg(feature = \"f{i:02}\")]\npub(crate) mod m{i:02};\n"))
        .collect()
}

#[test]
fn the_workflow_annotation_bytes_are_equal_for_two_parses_of_one_file() {
    let parser = GitHubActionsParser::new();
    let source = workflow(24);

    let first = annotation_bytes(&parser, ".github/workflows/ci.yml", &source);
    let second = annotation_bytes(&parser, ".github/workflows/ci.yml", &source);

    assert!(first == second, "the workflow annotation bytes differ");
}

#[test]
fn the_rust_annotation_bytes_are_equal_for_two_parses_of_one_file() {
    let parser = RustParser::new();
    let source = rust_modules(24);

    let first = annotation_bytes(&parser, "src/lib.rs", &source);
    let second = annotation_bytes(&parser, "src/lib.rs", &source);

    assert!(first == second, "the rust annotation bytes differ");
}
