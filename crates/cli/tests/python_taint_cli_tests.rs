//! Taint, reports and warnings of `soll affected pytest` on synthetic Python repositories.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};
use tempfile::TempDir;

const ROOT: &str = ".";
const EMPTY: &str = "";
const PASSING_TEST: &str = "def test_passes():\n    assert True\n";
const PYTHONPATH_INI: &str = "[pytest]\npythonpath = .\n";
const UNRELATED_CHANGE: &str = "app/other.py";
const PYTHON_PARSE_LIMIT: usize = 2 * 1024 * 1024;

const BASE: [(&str, &str); 6] = [
    ("pytest.ini", PYTHONPATH_INI),
    ("app/__init__.py", EMPTY),
    (UNRELATED_CHANGE, "def other():\n    return 1\n"),
    (
        "tests/test_other.py",
        "from app.other import other\n\n\ndef test_other():\n    assert other() == 1\n",
    ),
    ("tests/test_plain.py", PASSING_TEST),
    ("README.md", "# Fixture\n"),
];

const COMPUTED_IMPORT_LOADER: (&str, &str) = (
    "app/loader.py",
    "import importlib\nimport os\n\n\ndef load():\n    return importlib.import_module(os.environ[\"X\"])\n",
);
const TEST_OF_LOADER: (&str, &str) = (
    "tests/test_a.py",
    "from app.loader import load\n\n\ndef test_a():\n    assert load\n",
);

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

fn repository_with(extra: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in BASE.iter().chain(extra) {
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

struct PytestRun {
    envelope: Value,
    exit_code: i32,
}

impl PytestRun {
    fn data(&self) -> &Value {
        assert_eq!(self.envelope["ok"], true, "{}", self.envelope);
        &self.envelope["data"]
    }

    fn project(&self) -> &Value {
        self.data()["projects"]
            .as_array()
            .expect("the data has projects")
            .iter()
            .find(|project| project["rootdir"] == ROOT)
            .unwrap_or_else(|| panic!("no root project in {}", self.envelope["data"]))
    }

    fn test_files(&self) -> Vec<&str> {
        self.project()["testFiles"]
            .as_array()
            .expect("the project has test files")
            .iter()
            .filter_map(Value::as_str)
            .collect()
    }

    fn messages(&self, list: &str) -> Vec<&str> {
        self.envelope[list]
            .as_array()
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| entry["message"].as_str())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn files_with_errors(&self) -> Vec<&str> {
        self.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
            .iter()
            .filter_map(|error| error["file"].as_str())
            .collect()
    }
}

fn affected_pytest(repository: &Path, arguments: &[&str]) -> PytestRun {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest"])
        .args(arguments)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    PytestRun {
        envelope: serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}")),
        exit_code: output.status.code().expect("an exit code"),
    }
}

fn affected_by_unrelated_change(repository: &Path) -> PytestRun {
    affected_pytest(repository, &["--changed", UNRELATED_CHANGE])
}

#[test]
fn test_reaching_class4_site_selected_on_unrelated_change() {
    let repository = repository_with(&[COMPUTED_IMPORT_LOADER, TEST_OF_LOADER]);

    let run = affected_by_unrelated_change(repository.path());

    assert_eq!(run.test_files(), ["tests/test_a.py", "tests/test_other.py"]);
    assert_eq!(run.project()["runAll"], false);
    let loader_error = run.envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .find(|error| error["file"] == "app/loader.py")
        .unwrap_or_else(|| panic!("no error for app/loader.py in {}", run.envelope["errors"]));
    assert_eq!(loader_error["code"], "UNRESOLVED_IMPORT");
    assert!(loader_error["help"].is_string(), "{loader_error}");
}

#[test]
fn oversized_file_taints() {
    let mut oversized = String::from("VALUE = 1\n");
    oversized.extend(std::iter::repeat_n(' ', PYTHON_PARSE_LIMIT));
    oversized.push('\n');
    let repository = repository_with(&[
        ("app/big.py", &oversized),
        (
            "tests/test_big.py",
            "from app.big import VALUE\n\n\ndef test_big():\n    assert VALUE == 1\n",
        ),
    ]);

    let run = affected_by_unrelated_change(repository.path());

    assert_eq!(
        run.test_files(),
        ["tests/test_big.py", "tests/test_other.py"]
    );
}

#[test]
fn exec_reported_not_tainted() {
    let repository = repository_with(&[
        ("app/runner.py", "def run(code):\n    exec(code)\n"),
        (
            "tests/test_runner.py",
            "from app.runner import run\n\n\ndef test_run():\n    run(\"x = 1\")\n",
        ),
    ]);

    let run = affected_by_unrelated_change(repository.path());

    assert_eq!(run.test_files(), ["tests/test_other.py"]);
    assert!(
        run.files_with_errors().contains(&"app/runner.py"),
        "{}",
        run.envelope["errors"]
    );
}

#[test]
fn prod_unresolved_read_not_reported() {
    let repository = repository_with(&[
        (
            "app/reader.py",
            "import os\n\n\ndef read():\n    return open(os.environ[\"CONFIG\"]).read()\n",
        ),
        (
            "tests/test_reader.py",
            "from app.reader import read\n\n\ndef test_read():\n    assert read\n",
        ),
    ]);

    let run = affected_by_unrelated_change(repository.path());

    assert_eq!(run.test_files(), ["tests/test_other.py"]);
    assert!(
        !run.files_with_errors().contains(&"app/reader.py"),
        "{}",
        run.envelope["errors"]
    );
}

#[test]
fn conftest_unresolved_read_reported_and_taints() {
    let repository = repository_with(&[(
        "tests/conftest.py",
        "import os\n\nSETTINGS = open(os.environ[\"CONFIG\"]).read()\n",
    )]);

    let run = affected_by_unrelated_change(repository.path());

    assert_eq!(
        run.test_files(),
        ["tests/test_other.py", "tests/test_plain.py"]
    );
    assert!(
        run.files_with_errors().contains(&"tests/conftest.py"),
        "{}",
        run.envelope["errors"]
    );
}

#[test]
fn unresolved_read_in_a_file_that_python_files_collects_taints() {
    let repository = repository_with(&[
        (
            "pytest.ini",
            "[pytest]\npythonpath = .\npython_files = check_*.py test_*.py\n",
        ),
        ("app/version.py", "VERSION = \"1\"\n"),
        (
            "tests/check_version.py",
            "import os\n\nSOURCE = open(os.environ.get(\"VF\", \"app/version.py\")).read()\n\n\ndef test_version():\n    assert \"1\" in SOURCE\n",
        ),
    ]);

    let run = affected_pytest(repository.path(), &["--changed", "app/version.py"]);

    assert!(
        run.test_files().contains(&"tests/check_version.py"),
        "{}",
        run.data()
    );
}

#[test]
fn taint_survives_warm_graph_cache() {
    let repository = repository_with(&[COMPUTED_IMPORT_LOADER, TEST_OF_LOADER]);

    let cold = affected_by_unrelated_change(repository.path());
    let warm = affected_by_unrelated_change(repository.path());

    assert_eq!(
        cold.test_files(),
        ["tests/test_a.py", "tests/test_other.py"]
    );
    assert_eq!(cold.data(), warm.data());
    assert_eq!(cold.envelope["errors"], warm.envelope["errors"]);
    assert_eq!(cold.envelope["warnings"], warm.envelope["warnings"]);
}

#[test]
fn setup_py_pytest11_runs_all() {
    let repository = repository_with(&[(
        "setup.py",
        "from setuptools import setup\n\nsetup(entry_points={\"pytest11\": [\"extra = app.other\"]})\n",
    )]);

    let run = affected_by_unrelated_change(repository.path());

    assert_eq!(run.project()["runAll"], true);
    assert_eq!(
        run.project()["reasons"],
        json!([{"kind": "unreadEntryPoints", "path": "setup.py"}])
    );
    assert_eq!(run.data()["runAll"], true);
}

#[test]
fn unknown_addopts_option_is_a_warning_under_strict() {
    let repository = repository_with(&[(
        "pytest.ini",
        "[pytest]\npythonpath = .\naddopts = --frobnicate\n",
    )]);

    let run = affected_pytest(
        repository.path(),
        &["--changed", UNRELATED_CHANGE, "--strict"],
    );

    assert_eq!(run.exit_code, 0, "{}", run.envelope);
    assert!(
        run.messages("warnings")
            .iter()
            .any(|message| message.contains("--frobnicate")),
        "{}",
        run.envelope
    );
    assert!(
        !run.messages("errors")
            .iter()
            .any(|message| message.contains("--frobnicate")),
        "{}",
        run.envelope
    );
    assert_eq!(run.test_files(), ["tests/test_other.py"]);
}

#[test]
fn diagnose_detects_python() {
    let repository = repository_with(&[]);

    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("diagnose")
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("python = true"), "{stdout}");
    assert!(stdout.contains("pytest = true"), "{stdout}");
}
