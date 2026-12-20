//! `soll affected pytest` selects the test of a helper that runs `PREFIX/name` with a parameter.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const TEST_OF_THE_CASE: &str = "tests/test_prefix.py";

const BASE: [(&str, &str); 6] = [
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    ("tests/__init__.py", ""),
    (
        TEST_OF_THE_CASE,
        "from tests.helper import run\n\n\ndef test_case():\n    assert run(\"build\") == 0\n",
    ),
    ("scripts/build.sh", "exit 0\n"),
    ("scripts/other.sh", "exit 0\n"),
    ("docs/x.md", "text\n"),
];

const F_STRING_ARGV_HELPER: (&str, &str) = (
    "tests/helper.py",
    "import subprocess\n\n\ndef run(name):\n    return subprocess.run([f\"scripts/{name}.sh\"]).returncode\n",
);

const OS_PATH_JOIN_HELPER: (&str, &str) = (
    "tests/helper.py",
    "import os\nimport subprocess\n\n\ndef run(name):\n    return subprocess.run([os.path.join(\"scripts\", name + \".sh\")]).returncode\n",
);

const CONCATENATION_HELPER: (&str, &str) = (
    "tests/helper.py",
    "import subprocess\n\n\ndef run(name):\n    return subprocess.run([\"scripts/\" + name + \".sh\"]).returncode\n",
);

const SHELL_STRING_HELPER: (&str, &str) = (
    "tests/helper.py",
    "import subprocess\n\n\ndef run(name):\n    return subprocess.run(f\"scripts/{name}.sh\", shell=True).returncode\n",
);

const LITERAL_TEST: (&str, &str) = (
    TEST_OF_THE_CASE,
    "import subprocess\n\n\ndef test_case():\n    assert subprocess.run([\"scripts/build.sh\"]).returncode == 0\n",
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

fn selected_by(helper: (&'static str, &'static str), changed: &str) -> Vec<String> {
    let repository = repository(&files_with(helper));
    let envelope = affected_pytest(repository.path(), changed);
    test_files(&envelope)
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[test]
fn change_of_a_script_selects_the_test_of_an_f_string_program_word() {
    assert_eq!(
        selected_by(F_STRING_ARGV_HELPER, "scripts/build.sh"),
        [TEST_OF_THE_CASE]
    );
}

#[test]
fn change_of_a_script_selects_the_test_of_an_os_path_join_program_word() {
    assert_eq!(
        selected_by(OS_PATH_JOIN_HELPER, "scripts/build.sh"),
        [TEST_OF_THE_CASE]
    );
}

#[test]
fn change_of_a_script_selects_the_test_of_a_concatenated_program_word() {
    assert_eq!(
        selected_by(CONCATENATION_HELPER, "scripts/build.sh"),
        [TEST_OF_THE_CASE]
    );
}

#[test]
fn change_of_a_script_selects_the_test_of_a_shell_string_program_word() {
    assert_eq!(
        selected_by(SHELL_STRING_HELPER, "scripts/build.sh"),
        [TEST_OF_THE_CASE]
    );
}

#[test]
fn change_of_another_script_in_the_directory_selects_the_test() {
    assert_eq!(
        selected_by(F_STRING_ARGV_HELPER, "scripts/other.sh"),
        [TEST_OF_THE_CASE]
    );
}

#[test]
fn change_of_an_unrelated_file_selects_no_test() {
    assert_eq!(
        selected_by(F_STRING_ARGV_HELPER, "docs/x.md"),
        Vec::<String>::new()
    );
}

#[test]
fn change_of_a_script_selects_the_test_that_runs_the_literal_path() {
    let repository = repository(&[BASE[0], BASE[1], LITERAL_TEST, BASE[3], BASE[4], BASE[5]]);

    let envelope = affected_pytest(repository.path(), "scripts/build.sh");

    assert_eq!(test_files(&envelope), [TEST_OF_THE_CASE]);
}
