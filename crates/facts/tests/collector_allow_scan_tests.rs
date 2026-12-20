use std::fs;
use std::path::{Path, PathBuf};

const COLLECT_LINT: &str = "clippy::disallowed_methods";

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn file_level_allows(source: &str) -> usize {
    let attribute = format!("#![allow({COLLECT_LINT})]");
    source
        .lines()
        .filter(|line| line.trim() == attribute)
        .count()
}

#[test]
fn no_test_file_allows_disallowed_methods_for_the_whole_file() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut sources = Vec::new();
    for entry in fs::read_dir(&crates).unwrap() {
        let tests = entry.unwrap().path().join("tests");
        if tests.is_dir() {
            rust_sources(&tests, &mut sources);
        }
    }
    assert!(!sources.is_empty(), "the scan found no test files");

    let mut offenders: Vec<String> = sources
        .iter()
        .filter(|path| file_level_allows(&fs::read_to_string(path).unwrap()) > 0)
        .map(|path| path.display().to_string())
        .collect();
    offenders.sort();

    assert!(
        offenders.is_empty(),
        "a file-level allow of {COLLECT_LINT} also hides later direct calls; use collect_for_test or a smaller item:\n{}",
        offenders.join("\n")
    );
}

#[test]
fn the_scan_counts_a_file_level_allow() {
    let source = format!("#![allow({COLLECT_LINT})]\n\nfn main() {{}}\n");
    assert_eq!(file_level_allows(&source), 1);
    assert_eq!(
        file_level_allows("#[allow(clippy::disallowed_methods)]\nfn f() {}\n"),
        0
    );
}
