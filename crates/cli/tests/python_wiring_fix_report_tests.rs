//! A report from a doctest text file has the Python code and help text of a report from a `.py` file.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const COMPUTED_IMPORT_DOCTEST: &str = "docs/test_x.txt";
const COMPUTED_IMPORT_MODULE: &str = "tests/test_y.py";
const EXEC_DOCTEST: &str = "docs/test_z.txt";

const FILES: [(&str, &str); 6] = [
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    ("app/__init__.py", ""),
    ("app/other.py", "def other():\n    return 1\n"),
    (
        COMPUTED_IMPORT_DOCTEST,
        ">>> import importlib\n>>> import os\n\n>>> m = importlib.import_module(os.environ.get(\"M\", \"os\"))\n",
    ),
    (
        COMPUTED_IMPORT_MODULE,
        "import importlib\nimport os\n\nm = importlib.import_module(os.environ.get(\"M\", \"os\"))\n\n\ndef test_y():\n    assert m\n",
    ),
    (
        EXEC_DOCTEST,
        "Runner\n======\n\n>>> code = \"x = 1\"\n>>> exec(code)\n",
    ),
];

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

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in FILES {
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

fn errors_of_affected_pytest(changed: &str) -> Vec<Value> {
    let repository = repository();
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", changed])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["errors"]
        .as_array()
        .cloned()
        .unwrap_or_else(|| panic!("the envelope has no errors: {envelope}"))
}

fn error_of<'a>(errors: &'a [Value], file: &str) -> &'a Value {
    errors
        .iter()
        .find(|error| error["file"] == file)
        .unwrap_or_else(|| panic!("no error for {file} in {errors:?}"))
}

#[test]
fn class4_site_in_doctest_text_reports_unresolved_import_with_help() {
    let errors = errors_of_affected_pytest(COMPUTED_IMPORT_MODULE);

    let doctest_error = error_of(&errors, COMPUTED_IMPORT_DOCTEST);
    assert_eq!(
        doctest_error["code"], "UNRESOLVED_IMPORT",
        "{doctest_error}"
    );
    assert!(doctest_error["help"].is_string(), "{doctest_error}");
}

#[test]
fn class4_site_in_python_module_reports_unresolved_import_with_help() {
    let errors = errors_of_affected_pytest(COMPUTED_IMPORT_MODULE);

    let module_error = error_of(&errors, COMPUTED_IMPORT_MODULE);
    assert_eq!(module_error["code"], "UNRESOLVED_IMPORT", "{module_error}");
    assert!(module_error["help"].is_string(), "{module_error}");
}

#[test]
fn class3_site_in_doctest_text_reports_unresolved_import() {
    let errors = errors_of_affected_pytest("app/other.py");

    let exec_error = error_of(&errors, EXEC_DOCTEST);
    assert_eq!(exec_error["code"], "UNRESOLVED_IMPORT", "{exec_error}");
}
