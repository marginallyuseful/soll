//! `soll affected pytest` selects the test of a helper that runs a repository script from an argv list without cwd=.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const TEST_OF_THE_CASE: &str = "tests/test_case.py";

const BASE: [(&str, &str); 6] = [
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    ("tests/__init__.py", ""),
    (
        TEST_OF_THE_CASE,
        "from tests.helper import build\n\n\ndef test_case():\n    assert build() == 0\n",
    ),
    ("tools/run.sh", "exit 0\n"),
    ("tools/other.sh", "exit 0\n"),
    ("envs/x/bin/f", "binary\n"),
];

const DOT_SLASH_HELPER: (&str, &str) = (
    "tests/helper.py",
    "import subprocess\n\n\ndef build():\n    return subprocess.run([\"./tools/run.sh\"]).returncode\n",
);

const PLAIN_HELPER: (&str, &str) = (
    "tests/helper.py",
    "import subprocess\n\n\ndef build():\n    return subprocess.run([\"tools/run.sh\"]).returncode\n",
);

const WRAPPER_HELPER: (&str, &str) = (
    "tests/helper.py",
    "import subprocess\n\n\ndef build():\n    return subprocess.run([\"conda\", \"run\", \"-p\", \"./envs/x\", \"python\", \"tools/gen.py\"]).returncode\n",
);

const OTHER_HELPER: (&str, &str) = (
    "tests/helper.py",
    "import subprocess\n\n\ndef build():\n    return subprocess.run([\"tools/other.sh\"]).returncode\n",
);

const NAME_HELPER: (&str, &str) = (
    "tests/helper.py",
    "import subprocess\n\n\ndef build():\n    return subprocess.run([\"git\", \"status\"]).returncode\n",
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

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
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
        .flat_map(|project| project["testFiles"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect()
}

fn files_with(helper: (&'static str, &'static str)) -> Vec<(&'static str, &'static str)> {
    BASE.into_iter().chain([helper]).collect()
}

#[test]
fn change_of_a_script_selects_the_test_of_a_dot_slash_program_word() {
    let repository = repository(&files_with(DOT_SLASH_HELPER));

    let envelope = affected_pytest(repository.path(), "tools/run.sh");

    assert_eq!(test_files(&envelope), [TEST_OF_THE_CASE]);
}

#[test]
fn change_of_a_script_selects_the_test_of_a_program_word_with_a_slash() {
    let repository = repository(&files_with(PLAIN_HELPER));

    let envelope = affected_pytest(repository.path(), "tools/run.sh");

    assert_eq!(test_files(&envelope), [TEST_OF_THE_CASE]);
}

#[test]
fn change_of_an_environment_file_selects_the_test_of_a_wrapper_word() {
    let repository = repository(&files_with(WRAPPER_HELPER));

    let envelope = affected_pytest(repository.path(), "envs/x/bin/f");

    assert_eq!(test_files(&envelope), [TEST_OF_THE_CASE]);
}

#[test]
fn change_of_another_script_does_not_select_the_test() {
    let repository = repository(&files_with(OTHER_HELPER));

    let envelope = affected_pytest(repository.path(), "tools/run.sh");

    assert!(test_files(&envelope).is_empty(), "{envelope}");
}

#[test]
fn change_of_a_script_does_not_select_the_test_of_a_program_name() {
    let repository = repository(&files_with(NAME_HELPER));

    let envelope = affected_pytest(repository.path(), "tools/run.sh");

    assert!(test_files(&envelope).is_empty(), "{envelope}");
}
