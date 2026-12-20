//! `soll affected pytest` selects the reader of a helper that reads `PREFIX / name` with a parameter.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const TEST_OF_THE_CASE: &str = "tests/test_case.py";

const BASE: [(&str, &str); 3] = [
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    ("tests/__init__.py", ""),
    (
        TEST_OF_THE_CASE,
        "from tests.utils import load\n\n\ndef test_case():\n    assert load(\"case.json\")\n",
    ),
];

const PATHLIB_HELPER: (&str, &str) = (
    "tests/utils.py",
    "import json\nfrom pathlib import Path\n\nDATA = Path(__file__).parent / \"data\"\n\n\ndef load(name):\n    return json.loads((DATA / name).read_text())\n",
);

const OS_PATH_HELPER: (&str, &str) = (
    "tests/utils.py",
    "import json\nimport os\n\nHERE = os.path.dirname(os.path.abspath(__file__))\n\n\ndef load(name):\n    with open(os.path.join(HERE, \"data\", name)) as handle:\n        return json.load(handle)\n",
);

const SUFFIX_HELPER: (&str, &str) = (
    "tests/utils.py",
    "import json\nimport os\n\nBASE = os.path.join(os.path.dirname(__file__), \"data\")\n\n\ndef load(name):\n    with open(os.path.join(BASE, name.removesuffix(\".json\") + \".json\")) as handle:\n        return json.load(handle)\n",
);

const F_STRING_HELPER: (&str, &str) = (
    "tests/utils.py",
    "import json\nimport os\n\nFIXTURES = os.path.join(os.path.dirname(__file__), \"data\")\n\n\ndef load(name):\n    with open(f\"{FIXTURES}/{name}\") as handle:\n        return json.load(handle)\n",
);

const CONCATENATION_HELPER: (&str, &str) = (
    "tests/utils.py",
    "import json\n\n\ndef load(name):\n    with open(\"tests/data/\" + name) as handle:\n        return json.load(handle)\n",
);

const CASE: (&str, &str) = ("tests/data/case.json", "{\"value\": 1}\n");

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
    BASE.into_iter().chain([helper, CASE]).collect()
}

#[test]
fn change_of_a_data_file_selects_the_reader_of_a_pathlib_helper() {
    let repository = repository(&files_with(PATHLIB_HELPER));

    let envelope = affected_pytest(repository.path(), CASE.0);

    assert_eq!(test_files(&envelope), [TEST_OF_THE_CASE]);
}

#[test]
fn change_of_a_data_file_selects_the_reader_of_an_os_path_join_helper() {
    let repository = repository(&files_with(OS_PATH_HELPER));

    let envelope = affected_pytest(repository.path(), CASE.0);

    assert_eq!(test_files(&envelope), [TEST_OF_THE_CASE]);
}

#[test]
fn change_of_a_data_file_selects_the_reader_of_a_helper_that_adds_a_suffix() {
    let repository = repository(&files_with(SUFFIX_HELPER));

    let envelope = affected_pytest(repository.path(), CASE.0);

    assert_eq!(test_files(&envelope), [TEST_OF_THE_CASE]);
}

#[test]
fn change_of_a_data_file_selects_the_reader_of_an_f_string_helper() {
    let repository = repository(&files_with(F_STRING_HELPER));

    let envelope = affected_pytest(repository.path(), CASE.0);

    assert_eq!(test_files(&envelope), [TEST_OF_THE_CASE]);
}

#[test]
fn change_of_a_data_file_selects_the_reader_of_a_concatenation_helper() {
    let repository = repository(&files_with(CONCATENATION_HELPER));

    let envelope = affected_pytest(repository.path(), CASE.0);

    assert_eq!(test_files(&envelope), [TEST_OF_THE_CASE]);
}
