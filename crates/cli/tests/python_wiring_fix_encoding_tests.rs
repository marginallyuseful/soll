//! A Python file or doctest text file that is not valid UTF-8 is selected and reported.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const CHANGED_MODULE: &str = "pkg/mod.py";
const SMALL_DOCTEST: &str = "tests/test_small.txt";
const BIG_DOCTEST: &str = "tests/test_big.txt";
const LATIN1_TEST: &str = "tests/test_x.py";
const OVERSIZED_BYTES: usize = 2_400_000;
const LATIN1_E_ACUTE: u8 = 0xE9;

const COMMON_FILES: [(&str, &[u8]); 3] = [
    (
        "pytest.ini",
        b"[pytest]\npythonpath = .\ndoctest_encoding = latin-1\n",
    ),
    ("pkg/__init__.py", b""),
    (CHANGED_MODULE, b"def f():\n    return 1\n"),
];

fn latin1_doctest_text(padding: usize) -> Vec<u8> {
    let mut text = b">>> from pkg.mod import f\n>>> f()\n1\ncaf".to_vec();
    text.push(LATIN1_E_ACUTE);
    text.push(b'\n');
    text.extend(std::iter::repeat_n(b' ', padding));
    text
}

fn latin1_python_test() -> Vec<u8> {
    let mut source =
        b"# -*- coding: latin-1 -*-\nimport pkg.mod\n\n\ndef test_x():\n    assert pkg.mod.f() == 1\n\n# caf"
            .to_vec();
    source.push(LATIN1_E_ACUTE);
    source.push(b'\n');
    source
}

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repository)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs")
        .status;
    assert!(status.success(), "git {args:?}");
}

fn repository(file: &str, content: &[u8]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in COMMON_FILES.into_iter().chain([(file, content)]) {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "-q", "-m", "synthetic fixture"],
    );
    repository
}

fn affected_pytest(repository: &Path) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", CHANGED_MODULE])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn selects(envelope: &Value, file: &str) -> bool {
    envelope["data"]["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|project| project["testFiles"].as_array().into_iter().flatten())
        .any(|selected| selected == file)
}

fn reports_with_the_relative_path(envelope: &Value, file: &str) -> bool {
    envelope["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|error| error["file"] == file)
}

#[test]
fn small_latin1_doctest_text_file_is_selected_and_reported() {
    let repository = repository(SMALL_DOCTEST, &latin1_doctest_text(0));

    let envelope = affected_pytest(repository.path());

    assert!(selects(&envelope, SMALL_DOCTEST), "{envelope}");
    assert!(
        reports_with_the_relative_path(&envelope, SMALL_DOCTEST),
        "{envelope}"
    );
}

#[test]
fn oversized_latin1_doctest_text_file_is_selected_and_reported() {
    let repository = repository(BIG_DOCTEST, &latin1_doctest_text(OVERSIZED_BYTES));

    let envelope = affected_pytest(repository.path());

    assert!(selects(&envelope, BIG_DOCTEST), "{envelope}");
    assert!(
        reports_with_the_relative_path(&envelope, BIG_DOCTEST),
        "{envelope}"
    );
}

#[test]
fn latin1_python_test_file_is_selected_and_reported_with_its_relative_path() {
    let repository = repository(LATIN1_TEST, &latin1_python_test());

    let envelope = affected_pytest(repository.path());

    assert!(selects(&envelope, LATIN1_TEST), "{envelope}");
    assert!(
        reports_with_the_relative_path(&envelope, LATIN1_TEST),
        "{envelope}"
    );
}

#[test]
fn warm_cache_run_reports_a_latin1_doctest_text_file_again() {
    let repository = repository(SMALL_DOCTEST, &latin1_doctest_text(0));
    affected_pytest(repository.path());

    let envelope = affected_pytest(repository.path());

    assert!(selects(&envelope, SMALL_DOCTEST), "{envelope}");
    assert!(
        reports_with_the_relative_path(&envelope, SMALL_DOCTEST),
        "{envelope}"
    );
}

#[test]
fn warm_cache_run_reports_a_latin1_python_test_file_again() {
    let repository = repository(LATIN1_TEST, &latin1_python_test());
    affected_pytest(repository.path());

    let envelope = affected_pytest(repository.path());

    assert!(selects(&envelope, LATIN1_TEST), "{envelope}");
    assert!(
        reports_with_the_relative_path(&envelope, LATIN1_TEST),
        "{envelope}"
    );
}
