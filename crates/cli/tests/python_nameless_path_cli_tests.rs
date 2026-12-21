//! `soll affected pytest` for test modules whose strings name no file or directory.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const ROOT: &str = ".";
const WIDE_DIRECTORY_FILES: usize = 20;
const UNRELATED_ROOT_FILE: &str = "filler_00.txt";
const TEST_WITH_NAMELESS_STRINGS: &str = "tests/test_nameless.py";
const TEST_THAT_LISTS_THE_ROOT: &str = "tests/test_listing.py";
const TEST_THAT_GLOBS_THE_ROOT: &str = "tests/test_globbing.py";

const BASE: [(&str, &str); 2] = [
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    (
        TEST_WITH_NAMELESS_STRINGS,
        "def test_stage(tag):\n    options = {\"cwd\": \".\"}\n    assert tag.replace(\".\", \"\") == options[\"cwd\"]\n",
    ),
];

const LISTS_THE_ROOT: (&str, &str) = (
    TEST_THAT_LISTS_THE_ROOT,
    "import os\n\n\ndef test_listing():\n    assert os.listdir(\".\")\n",
);

const RUNS_A_TOOL_ON_THE_ROOT: [(&str, &str); 4] = [
    (
        "tests/test_flake8.py",
        "import subprocess\n\n\ndef test_lint():\n    subprocess.run([\"flake8\", \".\"], check=True)\n",
    ),
    (
        "tests/test_black.py",
        "import subprocess\n\n\ndef test_format():\n    subprocess.run([\"black\", \"--check\", \".\"], check=True)\n",
    ),
    (
        "tests/test_tar.py",
        "import subprocess\n\n\ndef test_archive():\n    subprocess.run([\"tar\", \"-cf\", \"x.tar\", \".\"], check=True)\n",
    ),
    (
        "tests/test_cwd.py",
        "import subprocess\n\n\ndef test_lint_in_cwd():\n    subprocess.run([\"flake8\"], cwd=\".\")\n",
    ),
];

const HELPER_THAT_SCANS_ITS_PARAMETER: [(&str, &str); 3] = [
    (
        "tests/helpers.py",
        "from pathlib import Path\n\n\ndef read_all(d):\n    return sorted(Path(d).rglob(\"*.txt\"))\n",
    ),
    (
        "tests/test_tree.py",
        "from helpers import read_all\n\n\ndef test_tree():\n    assert read_all(\".\")\n",
    ),
    ("pkg/data/x.txt", "synthetic\n"),
];

const GLOBS_THE_ROOT: (&str, &str) = (
    TEST_THAT_GLOBS_THE_ROOT,
    "from pathlib import Path\n\n\ndef test_globbing():\n    assert sorted(Path(\".\").glob(\"*.cfg\"))\n",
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

fn filler_files() -> Vec<(String, String)> {
    (0..WIDE_DIRECTORY_FILES)
        .flat_map(|index| {
            [
                (format!("filler_{index:02}.txt"), format!("root {index}\n")),
                (
                    format!("tests/filler_{index:02}.txt"),
                    format!("tests {index}\n"),
                ),
            ]
        })
        .collect()
}

fn repository_with(extra: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let fixed = BASE
        .iter()
        .chain(extra)
        .map(|(path, content)| (path.to_string(), content.to_string()));
    for (path, content) in fixed.chain(filler_files()) {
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

fn test_files(envelope: &Value) -> Vec<&str> {
    assert_eq!(envelope["ok"], true, "{envelope}");
    envelope["data"]["projects"]
        .as_array()
        .expect("the data has projects")
        .iter()
        .filter(|project| project["rootdir"] == ROOT)
        .flat_map(|project| project["testFiles"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect()
}

#[test]
fn nameless_strings_do_not_select_a_test_for_an_unrelated_root_file() {
    let repository = repository_with(&[]);

    let envelope = affected_pytest(repository.path(), UNRELATED_ROOT_FILE);

    assert_eq!(
        test_files(&envelope),
        Vec::<&str>::new(),
        "{}",
        envelope["data"]
    );
}

#[test]
fn nameless_strings_do_not_select_a_test_for_a_file_of_a_wide_subdirectory() {
    let repository = repository_with(&[]);

    let envelope = affected_pytest(repository.path(), "tests/filler_00.txt");

    assert_eq!(
        test_files(&envelope),
        Vec::<&str>::new(),
        "{}",
        envelope["data"]
    );
}

#[test]
fn listing_the_root_selects_the_test_for_a_root_file() {
    let repository = repository_with(&[LISTS_THE_ROOT]);

    let envelope = affected_pytest(repository.path(), UNRELATED_ROOT_FILE);

    assert!(
        test_files(&envelope).contains(&TEST_THAT_LISTS_THE_ROOT),
        "{}",
        envelope["data"]
    );
}

#[test]
fn globbing_the_root_selects_the_test_for_a_root_file() {
    let repository = repository_with(&[GLOBS_THE_ROOT]);

    let envelope = affected_pytest(repository.path(), UNRELATED_ROOT_FILE);

    assert!(
        test_files(&envelope).contains(&TEST_THAT_GLOBS_THE_ROOT),
        "{}",
        envelope["data"]
    );
}

#[test]
fn a_tool_run_on_the_root_selects_its_test_for_an_unrelated_file() {
    let repository = repository_with(&RUNS_A_TOOL_ON_THE_ROOT);

    let envelope = affected_pytest(repository.path(), UNRELATED_ROOT_FILE);

    let selected = test_files(&envelope);
    for (test, _) in RUNS_A_TOOL_ON_THE_ROOT {
        assert!(selected.contains(&test), "{test}: {}", envelope["data"]);
    }
}

#[test]
fn known_limit_a_helper_that_scans_its_parameter_is_not_selected_for_a_dot_argument() {
    let repository = repository_with(&HELPER_THAT_SCANS_ITS_PARAMETER);

    let envelope = affected_pytest(repository.path(), "pkg/data/x.txt");

    assert!(
        !test_files(&envelope).contains(&"tests/test_tree.py"),
        "{}",
        envelope["data"]
    );
}
