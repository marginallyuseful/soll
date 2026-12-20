//! Taint of sys.path edits whose path comes from a temporary fixture parameter.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const UNRELATED_CHANGE: &str = "app/other.py";
const ALL_TESTS: [&str; 3] = [
    "tests/test_other.py",
    "tests/test_plain.py",
    "tests/test_site.py",
];

const BASE: [(&str, &str); 6] = [
    ("pytest.ini", "[pytest]\npythonpath = .\n"),
    ("app/__init__.py", ""),
    (UNRELATED_CHANGE, "def other():\n    return 1\n"),
    (
        "tests/test_other.py",
        "from app.other import other\n\n\ndef test_other():\n    assert other() == 1\n",
    ),
    (
        "tests/test_plain.py",
        "def test_passes():\n    assert True\n",
    ),
    (
        "tests/test_site.py",
        "def test_site(site_packages):\n    assert site_packages.is_dir()\n",
    ),
];

const TEMP_CONFTEST: &str = "import os\n\nimport pytest\n\n\n@pytest.fixture\ndef modules_tmp_path(tmp_path, monkeypatch):\n    rv = tmp_path / \"modules_tmp\"\n    rv.mkdir()\n    return rv\n\n\n@pytest.fixture\ndef modules_tmp_path_prefix(modules_tmp_path, monkeypatch):\n    return modules_tmp_path\n\n\n@pytest.fixture\ndef site_packages(modules_tmp_path, monkeypatch):\n    rv = modules_tmp_path / \"lib\" / \"site-packages\"\n    rv.mkdir(parents=True)\n    monkeypatch.syspath_prepend(os.fspath(rv))\n    return rv\n";

const REPOSITORY_OVERRIDE: (&str, &str) = (
    "tests/sub/conftest.py",
    "from pathlib import Path\n\nimport pytest\n\n\n@pytest.fixture\ndef modules_tmp_path():\n    return Path(__file__).parent / \"lib\"\n",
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

fn write_and_commit(repository: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        let file = repository.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository, &["add", "--all"]);
    git(repository, &["commit", "-q", "-m", "synthetic fixture"]);
}

fn repository_with(conftest: &str, extra: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    git(repository.path(), &["init", "-q"]);
    let files: Vec<(&str, &str)> = BASE
        .iter()
        .copied()
        .chain([("tests/conftest.py", conftest)])
        .chain(extra.iter().copied())
        .collect();
    write_and_commit(repository.path(), &files);
    repository
}

fn selected_by_unrelated_change(repository: &Path) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "pytest", "--changed", UNRELATED_CHANGE])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    let project = envelope["data"]["projects"]
        .as_array()
        .expect("the data has projects")
        .iter()
        .find(|project| project["rootdir"] == ".")
        .unwrap_or_else(|| panic!("no root project in {envelope}"));
    assert_eq!(project["runAll"], false, "{envelope}");
    let mut files: Vec<String> = project["testFiles"]
        .as_array()
        .expect("the project has test files")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    files.sort();
    files
}

#[test]
fn temporary_fixture_parameter_does_not_taint() {
    let repository = repository_with(TEMP_CONFTEST, &[]);

    assert_eq!(
        selected_by_unrelated_change(repository.path()),
        ["tests/test_other.py"]
    );
}

#[test]
fn second_run_taints_after_a_definition_returns_a_repository_path() {
    let repository = repository_with(TEMP_CONFTEST, &[]);
    let first = selected_by_unrelated_change(repository.path());

    write_and_commit(repository.path(), &[REPOSITORY_OVERRIDE]);
    let second = selected_by_unrelated_change(repository.path());

    assert_eq!(first, ["tests/test_other.py"]);
    assert_eq!(second, ALL_TESTS);
}

#[test]
fn definition_with_a_repository_path_in_another_conftest_taints() {
    let repository = repository_with(TEMP_CONFTEST, &[REPOSITORY_OVERRIDE]);

    assert_eq!(selected_by_unrelated_change(repository.path()), ALL_TESTS);
}

#[test]
fn parametrize_mark_over_the_fixture_name_taints() {
    let parametrized = (
        "tests/test_param.py",
        "import pytest\n\n\n@pytest.mark.parametrize(\"modules_tmp_path\", [\"lib\"])\ndef test_param(site_packages):\n    assert site_packages\n",
    );
    let repository = repository_with(TEMP_CONFTEST, &[parametrized]);

    let selected = selected_by_unrelated_change(repository.path());

    assert!(
        selected.contains(&"tests/test_plain.py".to_string()),
        "{selected:?}"
    );
}

#[test]
fn metafunc_parametrize_in_a_conftest_taints() {
    let generator = (
        "tests/sub/conftest.py",
        "def pytest_generate_tests(metafunc):\n    metafunc.parametrize(\"modules_tmp_path\", [\"lib\"])\n",
    );
    let repository = repository_with(TEMP_CONFTEST, &[generator]);

    assert_eq!(selected_by_unrelated_change(repository.path()), ALL_TESTS);
}

#[test]
fn computed_fixture_name_taints() {
    let computed = (
        "tests/sub/conftest.py",
        "import os\n\nimport pytest\n\n\n@pytest.fixture(name=os.environ[\"NAME\"])\ndef anything():\n    return 1\n",
    );
    let repository = repository_with(TEMP_CONFTEST, &[computed]);

    assert_eq!(selected_by_unrelated_change(repository.path()), ALL_TESTS);
}

#[test]
fn missing_repository_fixture_taints() {
    let without_definition = TEMP_CONFTEST.replace(
        "@pytest.fixture\ndef modules_tmp_path(tmp_path, monkeypatch):\n    rv = tmp_path / \"modules_tmp\"\n    rv.mkdir()\n    return rv\n",
        "",
    );
    let repository = repository_with(&without_definition, &[]);

    assert_eq!(selected_by_unrelated_change(repository.path()), ALL_TESTS);
}

const REPOSITORY_TMP_PATH: (&str, &str) = (
    "tests/sub/conftest.py",
    "from pathlib import Path\n\nimport pytest\n\n\n@pytest.fixture\ndef tmp_path():\n    return Path(__file__).parent / \"r2\"\n",
);

#[test]
fn repository_tmp_path_fixture_taints_the_files_that_use_the_parameter() {
    let repository = repository_with(TEMP_CONFTEST, &[REPOSITORY_TMP_PATH]);

    assert_eq!(selected_by_unrelated_change(repository.path()), ALL_TESTS);
}

#[test]
fn module_assignment_of_tmp_path_taints_the_files_that_use_the_parameter() {
    let assignment = (
        "tests/test_assign.py",
        "tmp_path = \"lib\"\n\n\ndef test_assign():\n    assert tmp_path\n",
    );
    let repository = repository_with(TEMP_CONFTEST, &[assignment]);

    let selected = selected_by_unrelated_change(repository.path());

    assert!(
        selected.contains(&"tests/test_plain.py".to_string()),
        "{selected:?}"
    );
}

#[test]
fn from_import_alias_of_the_fixture_name_taints() {
    let alias = [
        (
            "tests/helpers.py",
            "from pathlib import Path\n\nimport pytest\n\n\n@pytest.fixture\ndef repo_dir():\n    return Path(__file__).parent / \"sub\"\n",
        ),
        (
            "tests/test_alias.py",
            "from tests.helpers import repo_dir as modules_tmp_path\n\n\ndef test_alias(site_packages):\n    assert site_packages\n",
        ),
    ];
    let repository = repository_with(TEMP_CONFTEST, &alias);

    let selected = selected_by_unrelated_change(repository.path());

    assert!(
        selected.contains(&"tests/test_plain.py".to_string()),
        "{selected:?}"
    );
}

#[test]
fn aliased_parametrize_over_the_fixture_name_taints() {
    let parametrized = (
        "tests/test_param.py",
        "import pytest\n\nP = pytest.mark.parametrize\n\n\n@P(\"modules_tmp_path\", [\"lib2\"])\ndef test_param(site_packages):\n    assert site_packages\n",
    );
    let repository = repository_with(TEMP_CONFTEST, &[parametrized]);

    let selected = selected_by_unrelated_change(repository.path());

    assert!(
        selected.contains(&"tests/test_plain.py".to_string()),
        "{selected:?}"
    );
}

#[test]
fn temp_derived_definition_of_the_same_name_in_every_file_stays_temporary() {
    let second = (
        "tests/sub/conftest.py",
        "import pytest\n\n\n@pytest.fixture\ndef modules_tmp_path(tmp_path):\n    rv = tmp_path / \"second\"\n    return rv\n",
    );
    let repository = repository_with(TEMP_CONFTEST, &[second]);

    assert_eq!(
        selected_by_unrelated_change(repository.path()),
        ["tests/test_other.py"]
    );
}
