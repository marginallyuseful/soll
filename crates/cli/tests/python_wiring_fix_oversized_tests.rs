//! An oversized doctest text file that imports a changed module is selected or reported.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const DOCTEST_FILE: &str = "tests/test_big.txt";
const CHANGED_MODULE: &str = "pkg/mod.py";
const OVERSIZED_BYTES: usize = 2_400_000;

const FILES: [(&str, &str); 3] = [
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    ("pkg/__init__.py", ""),
    (CHANGED_MODULE, "def f():\n    return 1\n"),
];

fn oversized_doctest_text() -> String {
    let mut text = String::from(">>> from pkg.mod import f\n>>> f()\n1\n");
    text.extend(std::iter::repeat_n(' ', OVERSIZED_BYTES));
    text.push('\n');
    text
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

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let doctest = oversized_doctest_text();
    for (path, content) in FILES.into_iter().chain([(DOCTEST_FILE, doctest.as_str())]) {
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

fn affected_pytest(repository: &Path, changed: &str) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn selects_or_runs_all(envelope: &Value) -> bool {
    envelope["data"]["runAll"] == true
        || envelope["data"]["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|project| {
                project["runAll"] == true
                    || project["testFiles"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|file| file == DOCTEST_FILE)
            })
}

fn reports_the_doctest_file(envelope: &Value) -> bool {
    envelope["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|error| error.to_string().contains(DOCTEST_FILE))
}

#[test]
fn change_of_a_module_that_an_oversized_doctest_text_file_imports_is_selected_or_reported() {
    let repository = repository();

    let envelope = affected_pytest(repository.path(), CHANGED_MODULE);

    assert!(
        selects_or_runs_all(&envelope) || reports_the_doctest_file(&envelope),
        "{envelope}"
    );
}
