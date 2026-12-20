//! `soll affected pytest` on synthetic Python repositories.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};
use tempfile::TempDir;

const EMPTY: &str = "";
const ROOT: &str = ".";
const RAISING_CONFTEST: &str = "import pytest\n\n\n@pytest.fixture(autouse=True)\ndef fail_each_test():\n    raise RuntimeError(\"the root conftest ran\")\n";
const PASSING_TEST: &str = "def test_passes():\n    assert True\n";
const EMPTY_PYTEST_INI: &str = "[pytest]\n";

const SINGLE_PROJECT: [(&str, &str); 12] = [
    ("README.md", "# Fixture\n"),
    ("pytest.ini", EMPTY_PYTEST_INI),
    ("conftest.py", "pytest_plugins = [\"fixtures.database\"]\n"),
    ("fixtures/__init__.py", EMPTY),
    (
        "fixtures/database.py",
        "import pytest\n\n\n@pytest.fixture\ndef database():\n    return {}\n",
    ),
    ("pkg/__init__.py", EMPTY),
    ("pkg/mod.py", "def value():\n    return 1\n"),
    (
        "tests/conftest.py",
        "import pytest\n\n\n@pytest.fixture\ndef answer():\n    return 42\n",
    ),
    (
        "tests/helpers.py",
        "def double(value):\n    return value * 2\n",
    ),
    (
        "tests/test_helpers.py",
        "import helpers\n\n\ndef test_double():\n    assert helpers.double(2) == 4\n",
    ),
    (
        "tests/test_mod.py",
        "from pkg.mod import value\n\n\ndef test_value():\n    assert value() == 1\n",
    ),
    (
        "tests/unit/test_deep.py",
        "def test_deep(answer):\n    assert answer == 42\n",
    ),
];
const SINGLE_PROJECT_TESTS: [&str; 3] = [
    "tests/test_helpers.py",
    "tests/test_mod.py",
    "tests/unit/test_deep.py",
];

const API_CONFIG: &str = "services/api/pytest.ini";
const API_MODULE: &str = "services/api/app/orders.py";
const API_COMPILED_MODULE: &str = "services/api/app/fast.pyx";
const API_DATA_FILE: &str = "services/api/tests/data/case.json";
const WEB_CONFIG: &str = "services/web/pyproject.toml";
const TESTPATHS_OUTSIDE_THE_ROOTDIR: [(&str, &str); 3] = [
    (
        "services/api/pytest.ini",
        "[pytest]\ntestpaths = ../lib/tests\n",
    ),
    ("services/api/tests/test_api.py", PASSING_TEST),
    ("services/lib/tests/test_lib.py", PASSING_TEST),
];
const TWO_PROJECTS: [(&str, &str); 10] = [
    ("README.md", "# Fixture\n"),
    (API_CONFIG, EMPTY_PYTEST_INI),
    ("services/api/app/__init__.py", EMPTY),
    (API_MODULE, "def total():\n    return 3\n"),
    (API_COMPILED_MODULE, "def fast():\n    return 1\n"),
    (API_DATA_FILE, "{}\n"),
    (
        "services/api/tests/test_orders.py",
        "from app.orders import total\n\n\ndef test_total():\n    assert total() == 3\n",
    ),
    ("services/api/tests/unit/test_tax.py", PASSING_TEST),
    (
        WEB_CONFIG,
        "[tool.pytest.ini_options]\ntestpaths = [\"tests\"]\n",
    ),
    ("services/web/tests/test_pages.py", PASSING_TEST),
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

fn commit_all(repository: &Path, message: &str) {
    git(repository, &["add", "--all"]);
    git(repository, &["commit", "-q", "-m", message]);
}

fn write_file(repository: &Path, path: &str, content: &str) {
    let file = repository.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    std::fs::write(file, content).expect("a fixture file");
}

fn repository_with(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        write_file(repository.path(), path, content);
    }
    git(repository.path(), &["init", "-q"]);
    commit_all(repository.path(), "synthetic fixture");
    repository
}

fn with_file<'a>(
    files: &[(&'a str, &'a str)],
    path: &'a str,
    content: &'a str,
) -> Vec<(&'a str, &'a str)> {
    let mut replaced: Vec<(&str, &str)> = files
        .iter()
        .copied()
        .filter(|(existing, _)| *existing != path)
        .collect();
    replaced.push((path, content));
    replaced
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

    fn project(&self, rootdir: &str) -> &Value {
        self.data()["projects"]
            .as_array()
            .expect("the data has projects")
            .iter()
            .find(|project| project["rootdir"] == rootdir)
            .unwrap_or_else(|| panic!("no project {rootdir:?} in {}", self.envelope["data"]))
    }

    fn test_files(&self, rootdir: &str) -> Vec<&str> {
        self.project(rootdir)["testFiles"]
            .as_array()
            .expect("the project has test files")
            .iter()
            .filter_map(Value::as_str)
            .collect()
    }

    fn error_messages(&self) -> Vec<&str> {
        self.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
            .iter()
            .filter_map(|error| error["message"].as_str())
            .collect()
    }

    fn facts_cache(&self, counter: &str) -> u64 {
        self.envelope["timing"]["factsCache"][counter]
            .as_u64()
            .unwrap_or(0)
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

fn affected_by(repository: &Path, changed: &str) -> PytestRun {
    affected_pytest(repository, &["--changed", changed])
}

fn affected_by_the_deletion_of(deleted: &str) -> PytestRun {
    let repository = repository_with(&TWO_PROJECTS);
    git(repository.path(), &["rm", "-q", deleted]);
    commit_all(repository.path(), "delete a file");
    affected_by(repository.path(), deleted)
}

fn assert_each_project_runs_all(run: &PytestRun, rootdirs: &[&str], deleted: &str) {
    let projects = run.data()["projects"]
        .as_array()
        .expect("the data has projects");
    let found: Vec<&str> = projects
        .iter()
        .filter_map(|project| project["rootdir"].as_str())
        .collect();
    assert_eq!(found, rootdirs);
    for project in projects {
        assert_eq!(project["runAll"], true, "{project}");
        assert_eq!(project["cwd"], project["rootdir"], "{project}");
        let settings = if project["config"].is_null() {
            json!(["--rootdir", ".", "--confcutdir", "."])
        } else {
            json!(["--rootdir", "."])
        };
        assert_eq!(
            project["args"].as_array().map(|args| &args[2..]),
            settings.as_array().map(Vec::as_slice),
            "{project}"
        );
        assert_eq!(
            project["reasons"],
            json!([{"kind": "deletedFile", "path": deleted}]),
            "{project}"
        );
    }
    assert_eq!(run.data()["runAll"], true);
}

#[test]
fn conftest_change_selects_each_test_below_it() {
    let repository = repository_with(&SINGLE_PROJECT);

    let run = affected_by(repository.path(), "tests/conftest.py");

    assert_eq!(run.test_files(ROOT), SINGLE_PROJECT_TESTS);
    assert_eq!(run.project(ROOT)["runAll"], false);
}

#[test]
fn conftest_above_a_nested_config_selects_the_test_in_the_entry_of_each_config() {
    let repository = repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        ("conftest.py", RAISING_CONFTEST),
        ("sub/pytest.ini", EMPTY_PYTEST_INI),
        ("sub/tests/test_x.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "conftest.py");

    assert_eq!(
        *run.data(),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": "pytest.ini",
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["sub/tests/test_x.py"],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [],
                },
                {
                    "rootdir": "sub",
                    "config": "sub/pytest.ini",
                    "cwd": "sub",
                    "runAll": false,
                    "testFiles": ["tests/test_x.py"],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [],
                },
            ],
        })
    );
    assert!(
        run.error_messages().is_empty(),
        "{:?}",
        run.error_messages()
    );
}

#[test]
fn root_config_with_testpaths_lists_no_test_that_its_run_does_not_collect() {
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\ntestpaths = tests\n"),
        ("tests/test_root.py", PASSING_TEST),
        ("services/api/pytest.ini", "[pytest]\npythonpath = .\n"),
        ("services/api/app/__init__.py", EMPTY),
        (API_MODULE, "def total():\n    return 3\n"),
        (
            "services/api/tests/test_orders.py",
            "from app.orders import total\n\n\ndef test_total():\n    assert total() == 3\n",
        ),
    ]);

    let run = affected_by(repository.path(), "services/api/app/orders.py");

    assert_eq!(
        *run.data(),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": "pytest.ini",
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": [],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [],
                },
                {
                    "rootdir": "services/api",
                    "config": "services/api/pytest.ini",
                    "cwd": "services/api",
                    "runAll": false,
                    "testFiles": ["tests/test_orders.py"],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [],
                },
            ],
        })
    );
    assert!(
        run.error_messages().is_empty(),
        "{:?}",
        run.error_messages()
    );
}

#[test]
fn default_session_at_the_root_has_its_own_entry_next_to_a_nested_config() {
    let repository = repository_with(&[
        ("conftest.py", EMPTY),
        ("tests/test_root.py", PASSING_TEST),
        ("sub/pytest.ini", EMPTY_PYTEST_INI),
    ]);

    let run = affected_by(repository.path(), "tests/test_root.py");

    assert_eq!(
        *run.data(),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["tests/test_root.py"],
                    "args": ["-c","/dev/null","--rootdir",".","--confcutdir","."],
                    "reasons": [],
                },
                {
                    "rootdir": "sub",
                    "config": "sub/pytest.ini",
                    "cwd": "sub",
                    "runAll": false,
                    "testFiles": [],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [],
                },
            ],
        })
    );
}

#[test]
fn root_conftest_change_selects_a_test_below_a_nested_pyproject_in_the_default_root_entry() {
    let repository = repository_with(&[
        ("conftest.py", RAISING_CONFTEST),
        (
            "packages/a/pyproject.toml",
            "[project]\nname = \"a\"\nversion = \"1.0\"\n",
        ),
        ("packages/a/tests/test_a.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "conftest.py");

    assert_eq!(
        *run.data(),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["packages/a/tests/test_a.py"],
                    "args": ["-c","/dev/null","--rootdir",".","--confcutdir","."],
                    "reasons": [],
                },
                {
                    "rootdir": "packages/a",
                    "config": "packages/a/pyproject.toml",
                    "cwd": "packages/a",
                    "runAll": false,
                    "testFiles": ["tests/test_a.py"],
                    "args": ["-c","pyproject.toml","--rootdir","."],
                    "reasons": [],
                },
            ],
        })
    );
}

#[test]
fn pytest_ini_change_runs_all_tests_of_its_project() {
    let repository = repository_with(&TWO_PROJECTS);

    let run = affected_by(repository.path(), "services/api/pytest.ini");

    assert_eq!(
        *run.data(),
        json!({
            "runAll": true,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["services/api/tests/test_orders.py","services/api/tests/unit/test_tax.py"],
                    "args": ["-c","/dev/null","--rootdir",".","--confcutdir",".","--deselect","services/web/tests/test_pages.py::"],
                    "reasons": [],
                },
                {
                    "rootdir": "services/api",
                    "config": "services/api/pytest.ini",
                    "cwd": "services/api",
                    "runAll": true,
                    "testFiles": ["tests/test_orders.py","tests/unit/test_tax.py"],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [{"kind": "manifestChanged", "path": "services/api/pytest.ini"}],
                },
                {
                    "rootdir": "services/web",
                    "config": "services/web/pyproject.toml",
                    "cwd": "services/web",
                    "runAll": false,
                    "testFiles": [],
                    "args": ["-c","pyproject.toml","--rootdir","."],
                    "reasons": [],
                },
            ],
        })
    );
    assert!(
        run.error_messages().is_empty(),
        "{:?}",
        run.error_messages()
    );
}

#[test]
fn nested_config_with_testpaths_outside_its_rootdir_deselects_by_the_node_id_of_each_file() {
    let repository = repository_with(&TESTPATHS_OUTSIDE_THE_ROOTDIR);

    let run = affected_by(repository.path(), "services/lib/tests/test_lib.py");

    assert_eq!(
        *run.data(),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["services/lib/tests/test_lib.py"],
                    "args": ["-c","/dev/null","--rootdir",".","--confcutdir",".","--deselect","services/api/tests/test_api.py::"],
                    "reasons": [],
                },
                {
                    "rootdir": "services/api",
                    "config": "services/api/pytest.ini",
                    "cwd": "services/api",
                    "runAll": false,
                    "testFiles": ["../lib/tests/test_lib.py"],
                    "args": ["-c","pytest.ini","--rootdir",".","--deselect","tests/test_api.py::"],
                    "reasons": [],
                },
            ],
        })
    );
    assert!(
        run.error_messages().is_empty(),
        "{:?}",
        run.error_messages()
    );
}

#[test]
fn run_all_args_have_no_file_argument() {
    let repository = repository_with(&TESTPATHS_OUTSIDE_THE_ROOTDIR);

    let run = affected_by(repository.path(), "services/api/gone.py");

    assert_eq!(
        *run.data(),
        json!({
            "runAll": true,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": true,
                    "testFiles": [],
                    "args": ["-c","/dev/null","--rootdir",".","--confcutdir","."],
                    "reasons": [{"kind": "deletedFile", "path": "services/api/gone.py"}],
                },
                {
                    "rootdir": "services/api",
                    "config": "services/api/pytest.ini",
                    "cwd": "services/api",
                    "runAll": true,
                    "testFiles": [],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [{"kind": "deletedFile", "path": "services/api/gone.py"}],
                },
            ],
        })
    );
}

#[test]
fn pyproject_pytest_table_change_selects_the_tests_of_its_project() {
    let repository = repository_with(&TWO_PROJECTS);

    let run = affected_by(repository.path(), WEB_CONFIG);

    assert_eq!(run.test_files("services/web"), ["tests/test_pages.py"]);
    assert!(run.test_files("services/api").is_empty());
}

#[test]
fn pytest_plugins_module_change_selects_each_test_of_the_session() {
    let repository = repository_with(&SINGLE_PROJECT);

    let run = affected_by(repository.path(), "fixtures/database.py");

    assert_eq!(run.test_files(ROOT), SINGLE_PROJECT_TESTS);
}

#[test]
fn helper_change_selects_the_test_that_imports_it_without_an_init_file() {
    let repository = repository_with(&SINGLE_PROJECT);

    let run = affected_by(repository.path(), "tests/helpers.py");

    assert_eq!(run.test_files(ROOT), ["tests/test_helpers.py"]);
}

#[test]
fn package_init_change_selects_each_test_of_the_package() {
    let repository = repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        ("tests/__init__.py", EMPTY),
        ("tests/test_a.py", PASSING_TEST),
        ("tests/unit/__init__.py", EMPTY),
        ("tests/unit/test_b.py", PASSING_TEST),
        ("other/test_c.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/__init__.py");

    assert_eq!(
        run.test_files(ROOT),
        ["tests/test_a.py", "tests/unit/test_b.py"]
    );
}

#[test]
fn doctest_glob_file_change_selects_that_file() {
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\naddopts = --doctest-glob=*.txt\n"),
        ("docs/usage.txt", ">>> 1 + 1\n2\n"),
        ("tests/test_a.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "docs/usage.txt");

    assert_eq!(run.test_files(ROOT), ["docs/usage.txt"]);
    assert!(
        run.error_messages().is_empty(),
        "{:?}",
        run.error_messages()
    );
}

#[test]
fn test_files_are_relative_to_the_rootdir_of_their_project() {
    let repository = repository_with(&TWO_PROJECTS);

    let run = affected_by(repository.path(), API_MODULE);

    assert_eq!(run.test_files("services/api"), ["tests/test_orders.py"]);
    assert!(run.test_files("services/web").is_empty());
}

#[test]
fn repository_without_a_config_has_one_project_at_the_root() {
    let repository = repository_with(&[
        ("pkg/__init__.py", EMPTY),
        ("tests/test_a.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/test_a.py");

    assert_eq!(
        *run.data(),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": null,
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": ["tests/test_a.py"],
                    "args": ["-c","/dev/null","--rootdir",".","--confcutdir","."],
                    "reasons": [],
                },
            ],
        })
    );
}

#[test]
fn session_conftest_outside_the_chain_of_the_selected_test_is_no_argument() {
    let repository = repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        (
            "tools/conftest.py",
            "import pytest\n\n\ndef pytest_itemcollected(item):\n    item.add_marker(pytest.mark.filterwarnings(\"error\"))\n",
        ),
        (
            "tests/test_root.py",
            "import warnings\n\n\ndef test_root():\n    warnings.warn(\"old\", DeprecationWarning)\n",
        ),
    ]);

    let run = affected_by(repository.path(), "tests/test_root.py");

    assert_eq!(run.test_files(ROOT), ["tests/test_root.py"]);
    assert_eq!(
        run.project(ROOT)["args"],
        json!(["-c", "pytest.ini", "--rootdir", "."])
    );
}

#[test]
fn test_file_that_declares_pytest_plugins_is_collected_and_deselected() {
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\npythonpath = .\n"),
        (
            "myplug.py",
            "import os\n\nimport pytest\n\n\n@pytest.fixture(autouse=True)\ndef strict_mode():\n    os.environ[\"MODE\"] = \"strict\"\n",
        ),
        (
            "tests/test_a.py",
            "pytest_plugins = [\"myplug\"]\n\n\ndef test_a():\n    pass\n",
        ),
        (
            "tests/test_b.py",
            "import os\n\n\ndef test_b():\n    assert os.environ.get(\"MODE\") != \"strict\"\n",
        ),
    ]);

    let run = affected_by(repository.path(), "tests/test_b.py");

    assert_eq!(run.test_files(ROOT), ["tests/test_b.py"]);
    assert_eq!(
        run.project(ROOT)["args"],
        json!([
            "-c",
            "pytest.ini",
            "--rootdir",
            ".",
            "--deselect",
            "tests/test_a.py::"
        ])
    );
}

#[test]
fn config_entry_takes_the_confcutdir_of_its_addopts() {
    let repository = repository_with(&[
        ("conftest.py", RAISING_CONFTEST),
        ("pkg/pytest.ini", "[pytest]\naddopts = --confcutdir=..\n"),
        ("pkg/tests/test_p.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "conftest.py");

    assert_eq!(
        run.project("pkg")["args"],
        json!(["-c", "pytest.ini", "--rootdir", "."])
    );
    assert_eq!(
        run.project(ROOT)["args"],
        json!(["-c", "/dev/null", "--rootdir", ".", "--confcutdir", "."])
    );
}

#[test]
fn empty_selection_is_not_run_all() {
    let repository = repository_with(&SINGLE_PROJECT);

    let run = affected_by(repository.path(), "README.md");

    assert_eq!(
        *run.data(),
        json!({
            "runAll": false,
            "projects": [
                {
                    "rootdir": ".",
                    "config": "pytest.ini",
                    "cwd": ".",
                    "runAll": false,
                    "testFiles": [],
                    "args": ["-c","pytest.ini","--rootdir","."],
                    "reasons": [],
                },
            ],
        })
    );
    assert_eq!(run.exit_code, 0);
}

#[test]
fn unparsed_config_runs_all_tests_of_its_project() {
    let repository = repository_with(&with_file(&TWO_PROJECTS, API_CONFIG, "addopts = -q\n"));

    let run = affected_by(repository.path(), "README.md");

    assert_eq!(run.data()["runAll"], true);
    assert_eq!(
        *run.project("services/api"),
        json!({
            "rootdir": "services/api",
            "config": API_CONFIG,
            "cwd": "services/api",
            "runAll": true,
            "testFiles": [],
            "args": ["-c", "pytest.ini", "--rootdir", "."],
            "reasons": [{"kind": "unparsedConfig", "path": API_CONFIG}],
        })
    );
    assert_eq!(run.project("services/web")["runAll"], false);
}

#[test]
fn deleted_python_file_runs_all_tests_of_each_project() {
    let run = affected_by_the_deletion_of(API_MODULE);

    assert_each_project_runs_all(&run, &[ROOT, "services/api", "services/web"], API_MODULE);
}

#[test]
fn deleted_compiled_module_runs_all_tests_of_each_project() {
    let run = affected_by_the_deletion_of(API_COMPILED_MODULE);

    assert_each_project_runs_all(
        &run,
        &[ROOT, "services/api", "services/web"],
        API_COMPILED_MODULE,
    );
}

#[test]
fn deleted_data_file_runs_all_tests_of_each_project() {
    let run = affected_by_the_deletion_of(API_DATA_FILE);

    assert_each_project_runs_all(&run, &[ROOT, "services/api", "services/web"], API_DATA_FILE);
}

#[test]
fn deleted_file_runs_all_tests_of_each_project_on_a_warm_cache() {
    let repository = repository_with(&TWO_PROJECTS);
    affected_by(repository.path(), API_DATA_FILE);
    git(repository.path(), &["rm", "-q", API_DATA_FILE]);
    commit_all(repository.path(), "delete a file");

    let run = affected_by(repository.path(), API_DATA_FILE);

    assert_each_project_runs_all(&run, &[ROOT, "services/api", "services/web"], API_DATA_FILE);
}

#[test]
fn deleted_config_file_runs_all_tests_of_each_project() {
    let run = affected_by_the_deletion_of(API_CONFIG);

    assert_each_project_runs_all(&run, &[ROOT, "services/web"], API_CONFIG);
}

const ROOT_AND_NESTED_CONFIG: [(&str, &str); 5] = [
    ("requirements.txt", "requests==2.0\n"),
    ("pytest.ini", EMPTY_PYTEST_INI),
    ("tests/test_root.py", PASSING_TEST),
    ("pkg/pytest.ini", EMPTY_PYTEST_INI),
    ("pkg/tests/test_pkg.py", PASSING_TEST),
];
const ROOT_CONFIG_WITH_NESTED_PROJECTS: [(&str, &str); 6] = [
    ("pytest.ini", EMPTY_PYTEST_INI),
    ("packages/a/pyproject.toml", "[project]\nname = \"a\"\n"),
    ("packages/a/tests/test_a.py", PASSING_TEST),
    ("packages/b/tests/test_b.py", PASSING_TEST),
    ("packages/c/pytest.ini", EMPTY_PYTEST_INI),
    ("packages/c/tests/test_c.py", PASSING_TEST),
];

fn assert_manifest_runs_all(run: &PytestRun, run_all_rootdirs: &[&str], manifest: &str) {
    let projects = run.data()["projects"]
        .as_array()
        .expect("the data has projects");
    for project in projects {
        let runs_all = run_all_rootdirs
            .iter()
            .any(|rootdir| project["rootdir"] == *rootdir);
        let reasons = if runs_all {
            json!([{"kind": "manifestChanged", "path": manifest}])
        } else {
            json!([])
        };
        assert_eq!(project["runAll"], runs_all, "{project}");
        assert_eq!(project["reasons"], reasons, "{project}");
    }
    assert_eq!(run.data()["runAll"], !run_all_rootdirs.is_empty());
}

#[test]
fn root_requirements_change_runs_all_tests_of_each_entry() {
    let repository = repository_with(&ROOT_AND_NESTED_CONFIG);

    let run = affected_by(repository.path(), "requirements.txt");

    assert_manifest_runs_all(&run, &[ROOT, "pkg"], "requirements.txt");
    assert_eq!(
        run.project(ROOT)["args"],
        json!(["-c", "pytest.ini", "--rootdir", "."])
    );
    assert_eq!(
        run.project("pkg")["args"],
        json!(["-c", "pytest.ini", "--rootdir", "."])
    );
}

#[test]
fn nested_pyproject_without_pytest_table_runs_all_tests_of_its_project() {
    let repository = repository_with(&ROOT_CONFIG_WITH_NESTED_PROJECTS);

    let run = affected_by(repository.path(), "packages/a/pyproject.toml");

    assert_manifest_runs_all(&run, &[ROOT], "packages/a/pyproject.toml");
    assert_eq!(run.project("packages/c")["testFiles"], json!([]));
}

#[test]
fn requirements_directory_file_runs_all_tests_of_each_entry_below_its_parent() {
    let repository = repository_with(&with_file(
        &TWO_PROJECTS,
        "requirements/dev.txt",
        "pytest==8.0\n",
    ));

    let run = affected_by(repository.path(), "requirements/dev.txt");

    assert_manifest_runs_all(
        &run,
        &[ROOT, "services/api", "services/web"],
        "requirements/dev.txt",
    );
}

#[test]
fn python_version_file_runs_all_tests() {
    let repository = repository_with(&with_file(&TWO_PROJECTS, ".python-version", "3.12\n"));

    let run = affected_by(repository.path(), ".python-version");

    assert_manifest_runs_all(
        &run,
        &[ROOT, "services/api", "services/web"],
        ".python-version",
    );
}

#[test]
fn nested_manifest_change_runs_all_tests_of_its_entry_only() {
    let repository = repository_with(&with_file(
        &TWO_PROJECTS,
        "services/web/requirements.txt",
        "flask==3.0\n",
    ));

    let run = affected_by(repository.path(), "services/web/requirements.txt");

    assert_manifest_runs_all(&run, &["services/web"], "services/web/requirements.txt");
}

#[test]
fn other_text_file_change_is_not_run_all() {
    let repository = repository_with(&with_file(&TWO_PROJECTS, "docs/notes.txt", "notes\n"));

    let run = affected_by(repository.path(), "docs/notes.txt");

    assert_manifest_runs_all(&run, &[], "docs/notes.txt");
}

#[test]
fn strict_exits_1_with_an_error_in_the_list() {
    let repository = repository_with(&with_file(
        &SINGLE_PROJECT,
        "pytest.ini",
        "[pytest]\naddopts = -p fixtures.missing\n",
    ));

    let lenient = affected_by(repository.path(), "tests/helpers.py");
    let strict = affected_pytest(
        repository.path(),
        &["--changed", "tests/helpers.py", "--strict"],
    );

    assert_eq!(lenient.exit_code, 0);
    assert_eq!(strict.exit_code, 1);
    assert_eq!(strict.test_files(ROOT), ["tests/test_helpers.py"]);
    assert!(
        strict
            .error_messages()
            .iter()
            .any(|message| message.contains("fixtures.missing")),
        "{:?}",
        strict.error_messages()
    );
}

#[test]
fn strict_exits_0_with_an_empty_error_list() {
    let repository = repository_with(&SINGLE_PROJECT);

    let run = affected_pytest(
        repository.path(),
        &["--changed", "tests/helpers.py", "--strict"],
    );

    assert!(
        run.error_messages().is_empty(),
        "{:?}",
        run.error_messages()
    );
    assert_eq!(run.exit_code, 0);
    assert_eq!(run.test_files(ROOT), ["tests/test_helpers.py"]);
}

#[test]
fn warm_cache_gives_the_same_output() {
    let repository = repository_with(&SINGLE_PROJECT);

    let cold = affected_by(repository.path(), "tests/conftest.py");
    let warm = affected_by(repository.path(), "tests/conftest.py");

    assert!(
        cold.facts_cache("misses") > 0,
        "{}",
        cold.envelope["timing"]
    );
    assert_eq!(warm.facts_cache("misses"), 0);
    assert_eq!(cold.test_files(ROOT), SINGLE_PROJECT_TESTS);
    assert_eq!(cold.data(), warm.data());
    assert_eq!(cold.envelope["errors"], warm.envelope["errors"]);
}

const STRICT_MODE_PLUGIN: &str = "import pytest\n\n\n@pytest.fixture(autouse=True)\ndef strict_mode(monkeypatch):\n    monkeypatch.setenv(\"MODE\", \"strict\")\n";
const PLUGIN_DECLARING_TEST: &str = "pytest_plugins = [\"myplug\"]\n\n\ndef test_p():\n    pass\n";
const NOT_STRICT_TEST: &str =
    "import os\n\n\ndef test_b():\n    assert os.environ.get(\"MODE\") != \"strict\"\n";

fn assert_collects_like_the_full_run(run: &PytestRun, args: Value) {
    assert_eq!(run.data()["runAll"], false);
    assert_eq!(run.project(ROOT)["runAll"], false);
    assert_eq!(run.project(ROOT)["reasons"], json!([]));
    assert_eq!(run.project(ROOT)["args"], args);
}

fn assert_runs_all_for(run: &PytestRun, reasons: Value) {
    assert_eq!(run.data()["runAll"], true);
    assert_eq!(run.project(ROOT)["runAll"], true);
    assert_eq!(run.project(ROOT)["reasons"], reasons);
}

#[test]
fn testpaths_order_entry_deselects_the_plugin_declaring_file() {
    let repository = repository_with(&[
        (
            "pytest.ini",
            "[pytest]\ntestpaths = tests2 tests1\npythonpath = .\n",
        ),
        ("myplug.py", STRICT_MODE_PLUGIN),
        ("tests2/test_p.py", PLUGIN_DECLARING_TEST),
        ("tests1/test_b.py", NOT_STRICT_TEST),
    ]);

    let run = affected_by(repository.path(), "tests1/test_b.py");

    assert_eq!(run.test_files(ROOT), ["tests1/test_b.py"]);
    assert_eq!(
        run.project(ROOT)["args"],
        json!([
            "-c",
            "pytest.ini",
            "--rootdir",
            ".",
            "--deselect",
            "tests2/test_p.py::"
        ])
    );
}

#[test]
fn directory_order_entry_deselects_the_plugin_declaring_file() {
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\npythonpath = .\n"),
        ("myplug.py", STRICT_MODE_PLUGIN),
        ("tests/a/test_p.py", PLUGIN_DECLARING_TEST),
        ("tests/a-b/test_b.py", NOT_STRICT_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/a-b/test_b.py");

    assert_eq!(run.test_files(ROOT), ["tests/a-b/test_b.py"]);
    assert_eq!(
        run.project(ROOT)["args"],
        json!([
            "-c",
            "pytest.ini",
            "--rootdir",
            ".",
            "--deselect",
            "tests/a/test_p.py::"
        ])
    );
}

#[test]
fn test_files_are_sorted_by_path() {
    let repository = repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        ("tests/u/test_y.py", PASSING_TEST),
        ("tests/test_m.py", PASSING_TEST),
        ("tests/a/test_x.py", PASSING_TEST),
        ("tests/conftest.py", EMPTY),
    ]);

    let run = affected_by(repository.path(), "tests/conftest.py");

    assert_eq!(
        run.test_files(ROOT),
        ["tests/a/test_x.py", "tests/test_m.py", "tests/u/test_y.py"]
    );
}

#[test]
fn plugins_in_a_conftest_that_the_full_run_collects_keep_the_full_collection() {
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\npythonpath = .\n"),
        ("myplug.py", "def pytest_configure(config):\n    pass\n"),
        (
            "tools/conftest.py",
            "pytest_plugins = ['myplug']\n\n\ndef pytest_itemcollected(item):\n    pass\n",
        ),
        ("tests/test_root.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tools/conftest.py");

    assert_collects_like_the_full_run(&run, json!(["-c", "pytest.ini", "--rootdir", "."]));
}

#[test]
fn plugins_in_a_collected_conftest_on_the_chain_keep_the_full_collection() {
    let repository = repository_with(&[
        (
            "pytest.ini",
            "[pytest]\ntestpaths = tests\npythonpath = .\n",
        ),
        ("myplug.py", "X = 1\n"),
        ("tests/a/conftest.py", "pytest_plugins = ['myplug']\n"),
        ("tests/a/test_x.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/a/test_x.py");

    assert_collects_like_the_full_run(&run, json!(["-c", "pytest.ini", "--rootdir", "."]));
}

#[test]
fn pytest_configure_in_a_collected_conftest_outside_the_chain_keeps_the_full_collection() {
    let repository = repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        (
            "tools/conftest.py",
            "import os\n\n\ndef pytest_configure(config):\n    os.environ[\"MODE\"] = \"strict\"\n",
        ),
        (
            "tests/test_root.py",
            "import os\n\nMODE = os.environ.get(\"MODE\")\n\n\ndef test_root():\n    assert MODE == \"strict\"\n",
        ),
    ]);

    let run = affected_by(repository.path(), "tests/test_root.py");

    assert_collects_like_the_full_run(&run, json!(["-c", "pytest.ini", "--rootdir", "."]));
}

#[test]
fn pytest_addoption_in_a_collected_conftest_outside_the_chain_keeps_the_full_collection() {
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\naddopts = --level=x\n"),
        (
            "tools/conftest.py",
            "def pytest_addoption(parser):\n    parser.addoption(\"--level\", default=\"x\")\n",
        ),
        ("tests/test_root.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/test_root.py");

    assert_collects_like_the_full_run(&run, json!(["-c", "pytest.ini", "--rootdir", "."]));
}

#[test]
fn pytest_configure_in_an_initial_conftest_is_no_argument() {
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\ntestpaths = tests tools\n"),
        (
            "tools/conftest.py",
            "def pytest_configure(config):\n    pass\n",
        ),
        ("tests/test_root.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/test_root.py");

    assert_collects_like_the_full_run(&run, json!(["-c", "pytest.ini", "--rootdir", "."]));
}

#[test]
fn pytest_addoption_in_a_collected_conftest_on_the_chain_keeps_the_full_collection() {
    let repository = repository_with(&[
        (
            "pytest.ini",
            "[pytest]\ntestpaths = tests\naddopts = --level=x\n",
        ),
        (
            "tests/unit/conftest.py",
            "def pytest_addoption(parser):\n    parser.addoption(\"--level\", default=\"x\")\n",
        ),
        ("tests/unit/test_x.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/unit/test_x.py");

    assert_collects_like_the_full_run(&run, json!(["-c", "pytest.ini", "--rootdir", "."]));
}

const MODE_CONFTEST: &str =
    "import os\n\n\ndef pytest_configure(config):\n    os.environ[\"MODE\"] = \"strict\"\n";
const MODE_TEST: &str = "import os\n\nMODE = os.environ.get(\"MODE\")\n\n\ndef test_mode():\n    assert MODE == \"strict\"\n";

#[test]
fn pytest_ini_change_with_pytest_configure_in_a_collected_conftest_runs_all_for_the_manifest_only()
{
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\ntestpaths = tests\n"),
        ("tests/unit/conftest.py", MODE_CONFTEST),
        ("tests/unit/test_x.py", PASSING_TEST),
        ("tests/a/test_y.py", MODE_TEST),
    ]);

    let run = affected_by(repository.path(), "pytest.ini");

    assert_runs_all_for(
        &run,
        json!([{"kind": "manifestChanged", "path": "pytest.ini"}]),
    );
}

#[test]
fn pytest_configure_in_a_collected_conftest_on_the_chain_deselects_the_other_files() {
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\ntestpaths = tests\n"),
        ("tests/unit/conftest.py", MODE_CONFTEST),
        ("tests/unit/test_x.py", MODE_TEST),
        ("tests/a/test_y.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/unit/test_x.py");

    assert_collects_like_the_full_run(
        &run,
        json!([
            "-c",
            "pytest.ini",
            "--rootdir",
            ".",
            "--deselect",
            "tests/a/test_y.py::"
        ]),
    );
}

const SESSIONSTART_CONFTEST: &str =
    "import os\n\n\ndef pytest_sessionstart(session):\n    os.environ[\"READY\"] = \"1\"\n";
const READY_TEST: &str =
    "import os\n\n\ndef test_ready():\n    assert os.environ.get(\"READY\") == \"1\"\n";
const MODULE_LEVEL_CONFTEST: &str = "import os\n\nos.environ[\"MODE\"] = \"x\"\n";
const IMPORT_TIME_MODE_TEST: &str =
    "import os\n\nMODE = os.environ.get(\"MODE\")\n\n\ndef test_mode():\n    assert MODE == \"x\"\n";

#[test]
fn glob_testpaths_entry_collects_like_the_full_run_and_deselects_the_other_files() {
    let repository = repository_with(&[
        (
            "pytest.ini",
            "[pytest]\ntestpaths = tests/z* tests/a*\npythonpath = .\n",
        ),
        ("myplug.py", STRICT_MODE_PLUGIN),
        ("tests/zz/test_p.py", PLUGIN_DECLARING_TEST),
        ("tests/aa/test_b.py", NOT_STRICT_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/aa/test_b.py");

    assert_eq!(run.test_files(ROOT), ["tests/aa/test_b.py"]);
    assert_eq!(
        run.project(ROOT)["args"],
        json!([
            "-c",
            "pytest.ini",
            "--rootdir",
            ".",
            "--deselect",
            "tests/zz/test_p.py::"
        ])
    );
}

#[test]
fn pytest_sessionstart_in_a_collected_conftest_keeps_the_full_collection() {
    let repository = repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        ("tools/conftest.py", SESSIONSTART_CONFTEST),
        ("tests/test_root.py", READY_TEST),
        ("tests/test_other.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/test_root.py");

    assert_eq!(run.project(ROOT)["runAll"], false);
    assert_eq!(run.test_files(ROOT), ["tests/test_root.py"]);
    assert_eq!(
        run.project(ROOT)["args"],
        json!([
            "-c",
            "pytest.ini",
            "--rootdir",
            ".",
            "--deselect",
            "tests/test_other.py::"
        ])
    );
}

#[test]
fn module_level_code_in_a_collected_conftest_keeps_the_full_collection() {
    let repository = repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        ("tools/conftest.py", MODULE_LEVEL_CONFTEST),
        ("tests/test_root.py", IMPORT_TIME_MODE_TEST),
        ("tests/test_other.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/test_root.py");

    assert_eq!(run.project(ROOT)["runAll"], false);
    assert_eq!(run.test_files(ROOT), ["tests/test_root.py"]);
    assert_eq!(
        run.project(ROOT)["args"],
        json!([
            "-c",
            "pytest.ini",
            "--rootdir",
            ".",
            "--deselect",
            "tests/test_other.py::"
        ])
    );
}

const API_MODE_TEST: &str =
    "import os\n\n\ndef test_api():\n    assert os.environ.get(\"MODE\") != \"strict\"\n";
const MYPLUG_SETUP: &str = "from setuptools import setup\n\nsetup(\n    name=\"myplug\",\n    packages=[\"myplug\"],\n    entry_points={\"pytest11\": [\"myplug = myplug.plugin\"]},\n)\n";
const MYPLUG_PLUGIN: &str = "import os\n\nimport pytest\n\n\n@pytest.fixture(autouse=True)\ndef strict_mode():\n    os.environ[\"MODE\"] = \"strict\"\n";

#[test]
fn setup_py_pytest11_entry_points_run_all_tests_of_each_entry() {
    let repository = repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        ("tests/test_root.py", PASSING_TEST),
        ("services/api/pytest.ini", EMPTY_PYTEST_INI),
        ("services/api/tests/test_api.py", API_MODE_TEST),
        ("plugins/myplug/setup.py", MYPLUG_SETUP),
        ("plugins/myplug/myplug/__init__.py", EMPTY),
        ("plugins/myplug/myplug/plugin.py", MYPLUG_PLUGIN),
    ]);

    let run = affected_by(repository.path(), "plugins/myplug/myplug/plugin.py");

    for rootdir in [ROOT, "services/api"] {
        assert_eq!(run.project(rootdir)["runAll"], true, "{}", run.data());
        assert_eq!(
            run.project(rootdir)["reasons"],
            json!([{"kind": "unreadEntryPoints", "path": "plugins/myplug/setup.py"}])
        );
    }
}

#[test]
fn file_outside_the_rootdir_with_the_node_id_of_an_unselected_file_inside_is_not_deselected() {
    let repository = repository_with(&[
        (
            "pkg/pytest.ini",
            "[pytest]\ntestpaths = sub ../shared\naddopts = --import-mode=importlib\n",
        ),
        ("pkg/sub/test_x.py", PASSING_TEST),
        ("pkg/sub/test_y.py", PASSING_TEST),
        ("shared/sub/test_x.py", PASSING_TEST),
    ]);

    let run = affected_pytest(
        repository.path(),
        &["--changed", "shared/sub/test_x.py", "pkg/sub/test_y.py"],
    );

    let project = run.project("pkg");
    assert_eq!(project["runAll"], false, "{project}");
    assert_eq!(project["reasons"], json!([]));
    assert_eq!(
        project["testFiles"],
        json!(["sub/test_y.py", "../shared/sub/test_x.py"])
    );
    assert_eq!(
        project["args"],
        json!(["-c", "pytest.ini", "--rootdir", "."])
    );
}

const OUTSIDE_TEST_FILES: [(&str, &str); 4] = [
    ("pkg/sub/test_y.py", PASSING_TEST),
    ("shared/a/test_a.py", PASSING_TEST),
    ("shared/b/test_b.py", PASSING_TEST),
    ("shared/test_top.py", PASSING_TEST),
];

fn outside_test_files_with(config: &str) -> TempDir {
    let mut files = vec![("pkg/pytest.ini", config)];
    files.extend(OUTSIDE_TEST_FILES);
    repository_with(&files)
}

#[test]
fn testpaths_entry_outside_the_rootdir_gives_node_ids_relative_to_it() {
    let repository = outside_test_files_with(
        "[pytest]\ntestpaths = sub ../shared\naddopts = --import-mode=importlib\n",
    );

    let run = affected_by(repository.path(), "shared/a/test_a.py");

    let project = run.project("pkg");
    assert_eq!(project["runAll"], false, "{project}");
    assert_eq!(project["testFiles"], json!(["../shared/a/test_a.py"]));
    assert_eq!(
        project["args"],
        json!([
            "-c",
            "pytest.ini",
            "--rootdir",
            ".",
            "--deselect",
            "b/test_b.py::",
            "--deselect",
            "sub/test_y.py::",
            "--deselect",
            "test_top.py::",
        ])
    );
}

#[test]
fn glob_testpaths_entry_gives_node_ids_relative_to_each_match() {
    let repository = outside_test_files_with("[pytest]\ntestpaths = ../shared/*\n");

    let run = affected_by(repository.path(), "shared/b/test_b.py");

    let project = run.project("pkg");
    assert_eq!(project["runAll"], false, "{project}");
    assert_eq!(project["testFiles"], json!(["../shared/b/test_b.py"]));
    assert_eq!(
        project["args"],
        json!([
            "-c",
            "pytest.ini",
            "--rootdir",
            ".",
            "--deselect",
            "::",
            "--deselect",
            "sub/test_y.py::",
            "--deselect",
            "test_a.py::",
        ])
    );
}

#[test]
fn file_argument_outside_the_rootdir_has_an_empty_node_id() {
    let repository = outside_test_files_with("[pytest]\naddopts = ../shared/test_top.py sub\n");

    let run = affected_by(repository.path(), "pkg/sub/test_y.py");

    let project = run.project("pkg");
    assert_eq!(project["runAll"], false, "{project}");
    assert_eq!(project["testFiles"], json!(["sub/test_y.py"]));
    assert_eq!(
        project["args"],
        json!(["-c", "pytest.ini", "--rootdir", ".", "--deselect", "::"])
    );
}

#[test]
fn file_below_two_initial_paths_outside_the_rootdir_runs_all_tests_of_its_entry() {
    let repository = outside_test_files_with("[pytest]\ntestpaths = ../shared ../shared/a\n");

    let run = affected_by(repository.path(), "shared/b/test_b.py");

    let project = run.project("pkg");
    assert_eq!(project["runAll"], true, "{project}");
    assert_eq!(
        project["reasons"],
        json!([{"kind": "testFilesOutsideRootdir", "path": "shared/a/test_a.py"}])
    );
    assert_eq!(
        project["args"],
        json!(["-c", "pytest.ini", "--rootdir", "."])
    );
}

const AFTER_DESELECT_HOOKS: [&str; 3] = [
    "def pytest_collection_finish(session):\n    os.environ[\"N\"] = str(len(session.items))\n",
    "def pytest_collection_modifyitems(items):\n    os.environ[\"N\"] = str(len(items))\n",
    "def pytest_runtestloop(session):\n    os.environ[\"N\"] = str(len(session.items))\n",
];
const ITEM_COUNT_TEST: &str =
    "import os\n\n\ndef test_n():\n    assert os.environ[\"N\"] == \"1\"\n";

#[test]
fn hook_after_the_deselect_step_in_a_loaded_conftest_runs_all_tests_of_its_entry() {
    for hook in AFTER_DESELECT_HOOKS {
        let conftest = format!("import os\n\n\n{hook}");
        let repository = repository_with(&[
            ("pytest.ini", EMPTY_PYTEST_INI),
            ("conftest.py", &conftest),
            ("tests/test_n.py", ITEM_COUNT_TEST),
            ("tests/test_other.py", PASSING_TEST),
        ]);

        let run = affected_by(repository.path(), "tests/test_n.py");

        assert_eq!(run.project(ROOT)["runAll"], true, "{hook}: {}", run.data());
        assert_eq!(
            run.project(ROOT)["reasons"],
            json!([{"kind": "afterDeselectHook", "path": "conftest.py"}])
        );
        assert_eq!(
            run.project(ROOT)["args"],
            json!(["-c", "pytest.ini", "--rootdir", "."])
        );
    }
}

#[test]
fn hook_after_the_deselect_step_in_a_session_conftest_outside_the_rootdir_runs_all_tests_of_its_entry(
) {
    let conftest = format!("import os\n\n\n{}", AFTER_DESELECT_HOOKS[0]);
    let repository = repository_with(&[
        ("pkg/pytest.ini", "[pytest]\ntestpaths = ../shared/tests\n"),
        ("shared/tests/conftest.py", &conftest),
        ("shared/tests/test_n.py", ITEM_COUNT_TEST),
        ("shared/tests/test_other.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "shared/tests/test_n.py");

    assert_eq!(run.project("pkg")["runAll"], true, "{}", run.data());
    assert_eq!(
        run.project("pkg")["reasons"],
        json!([{"kind": "afterDeselectHook", "path": "shared/tests/conftest.py"}])
    );
}

#[test]
fn hook_after_the_deselect_step_in_a_plugin_module_runs_all_tests_of_each_entry() {
    let repository = repository_with(&[
        ("pytest.ini", "[pytest]\npythonpath = .\naddopts = -p myplug\n"),
        (
            "myplug.py",
            "import os\n\n\ndef pytest_collection_finish(session):\n    os.environ[\"N\"] = str(len(session.items))\n",
        ),
        ("tests/test_n.py", ITEM_COUNT_TEST),
        ("tests/test_other.py", PASSING_TEST),
    ]);

    let run = affected_by(repository.path(), "tests/test_n.py");

    assert_eq!(
        run.project(ROOT)["reasons"],
        json!([{"kind": "afterDeselectHook", "path": "myplug.py"}])
    );
}

const MYPLUG_PYPROJECT: &str =
    "[project]\nname = \"myplug\"\nversion = \"0.1\"\npackages = [\"myplug\"]\n";
const MYPLUG_PYPROJECT_WITH_ENTRY_POINT: &str = "[project]\nname = \"myplug\"\nversion = \"0.1\"\npackages = [\"myplug\"]\n\n[project.entry-points.pytest11]\nmyplug = \"myplug.plugin\"\n";
const MYPLUG_SETUP_CFG: &str = "[metadata]\nname = myplug\n";
const MYPLUG_SETUP_CFG_WITH_ENTRY_POINT: &str =
    "[metadata]\nname = myplug\n\n[options.entry_points]\npytest11 =\n    myplug = myplug.plugin\n";

fn affected_by_a_manifest_edit(manifest: &str, before: &str, after: &str) -> PytestRun {
    let repository = repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        ("tests/test_root.py", PASSING_TEST),
        ("services/api/pytest.ini", EMPTY_PYTEST_INI),
        ("services/api/tests/test_api.py", API_MODE_TEST),
        (manifest, before),
        ("plugins/myplug/myplug/__init__.py", EMPTY),
        ("plugins/myplug/myplug/plugin.py", MYPLUG_PLUGIN),
    ]);
    write_file(repository.path(), manifest, after);
    commit_all(repository.path(), "edit the manifest");
    affected_by(repository.path(), manifest)
}

fn assert_each_entry_runs_all_for_the_declaration(run: &PytestRun, manifest: &str) {
    let declaration = json!({"kind": "entryPointsChanged", "path": manifest});
    for rootdir in [ROOT, "services/api"] {
        let project = run.project(rootdir);
        assert_eq!(project["runAll"], true, "{}", run.data());
        assert!(
            project["reasons"]
                .as_array()
                .is_some_and(|reasons| reasons.contains(&declaration)),
            "{project}"
        );
    }
    let unread = json!({"kind": "unreadEntryPoints", "path": manifest});
    let other_reasons: Vec<&Value> = run.project("services/api")["reasons"]
        .as_array()
        .expect("the project has reasons")
        .iter()
        .filter(|reason| **reason != declaration && **reason != unread)
        .collect();
    assert!(other_reasons.is_empty(), "{other_reasons:?}");
}

#[test]
fn pyproject_change_that_adds_a_pytest11_group_runs_all_tests_of_each_entry() {
    let manifest = "plugins/myplug/pyproject.toml";

    let run = affected_by_a_manifest_edit(
        manifest,
        MYPLUG_PYPROJECT,
        MYPLUG_PYPROJECT_WITH_ENTRY_POINT,
    );

    assert_each_entry_runs_all_for_the_declaration(&run, manifest);
}

#[test]
fn pyproject_change_that_removes_a_pytest11_group_runs_all_tests_of_each_entry() {
    let manifest = "plugins/myplug/pyproject.toml";

    let run = affected_by_a_manifest_edit(
        manifest,
        MYPLUG_PYPROJECT_WITH_ENTRY_POINT,
        MYPLUG_PYPROJECT,
    );

    assert_each_entry_runs_all_for_the_declaration(&run, manifest);
}

#[test]
fn setup_cfg_change_that_adds_a_pytest11_group_runs_all_tests_of_each_entry() {
    let manifest = "plugins/myplug/setup.cfg";

    let run = affected_by_a_manifest_edit(
        manifest,
        MYPLUG_SETUP_CFG,
        MYPLUG_SETUP_CFG_WITH_ENTRY_POINT,
    );

    assert_each_entry_runs_all_for_the_declaration(&run, manifest);
}

#[test]
fn unreadable_pyproject_change_runs_all_tests_of_each_entry() {
    let manifest = "plugins/myplug/pyproject.toml";

    let run = affected_by_a_manifest_edit(manifest, MYPLUG_PYPROJECT, "[project\nname = \n");

    assert_each_entry_runs_all_for_the_declaration(&run, manifest);
}

#[test]
fn pyproject_change_without_a_pytest11_group_keeps_the_project_scope() {
    let manifest = "plugins/myplug/pyproject.toml";

    let run = affected_by_a_manifest_edit(
        manifest,
        MYPLUG_PYPROJECT,
        "[project]\nname = \"myplug\"\nversion = \"0.2\"\npackages = [\"myplug\"]\n",
    );

    assert_eq!(
        run.project("services/api")["runAll"],
        false,
        "{}",
        run.data()
    );
    assert_eq!(run.project("services/api")["reasons"], json!([]));
}

const ITEM_LIST_READERS: [&str; 3] = [
    "def pytest_deselected(items):\n    os.environ[\"N\"] = str(len(items))\n",
    "def pytest_report_collectionfinish(config, start_path, items):\n    os.environ[\"N\"] = str(len(items))\n    return []\n",
    "@pytest.hookimpl(hookwrapper=True)\ndef pytest_collection(session):\n    yield\n    os.environ[\"N\"] = str(len(session.items))\n",
];

#[test]
fn hook_that_reads_the_item_list_or_the_deselected_items_runs_all_tests_of_its_entry() {
    for hook in ITEM_LIST_READERS {
        let conftest = format!("import os\n\nimport pytest\n\n\n{hook}");
        let repository = repository_with(&[
            ("pytest.ini", EMPTY_PYTEST_INI),
            ("conftest.py", &conftest),
            ("tests/test_n.py", ITEM_COUNT_TEST),
            ("tests/test_other.py", PASSING_TEST),
        ]);

        let run = affected_by(repository.path(), "tests/test_n.py");

        assert_eq!(run.project(ROOT)["runAll"], true, "{hook}: {}", run.data());
        assert_eq!(
            run.project(ROOT)["reasons"],
            json!([{"kind": "afterDeselectHook", "path": "conftest.py"}])
        );
        assert_eq!(
            run.project(ROOT)["args"],
            json!(["-c", "pytest.ini", "--rootdir", "."])
        );
    }
}

const MYPY_ONLY_MODULE: &str = "pkg/types.py";
const MYPY_PROJECT_FILES: [(&str, &str); 3] = [
    (MYPY_ONLY_MODULE, "VALUE: int = 1\n"),
    ("tests/test_a.py", PASSING_TEST),
    ("tests/test_b.py", PASSING_TEST),
];
const PYPROJECT_WITH_MYPY: &str = "[tool.pytest.ini_options]\naddopts = \"--mypy\"\n";

fn mypy_project(config: &str, content: &str) -> TempDir {
    let mut files = MYPY_PROJECT_FILES.to_vec();
    files.push((config, content));
    repository_with(&files)
}

fn assert_checker_plugin_runs_all(run: &PytestRun, config: &str, option: &str) {
    assert_eq!(run.data()["runAll"], true, "{}", run.data());
    assert_eq!(run.project(ROOT)["runAll"], true);
    assert_eq!(
        run.project(ROOT)["reasons"],
        json!([{"kind": "checkerPlugin", "option": option}])
    );
    assert_eq!(
        run.project(ROOT)["args"],
        json!(["-c", config, "--rootdir", "."])
    );
}

#[test]
fn mypy_option_in_pytest_ini_addopts_runs_all_tests_of_its_entry() {
    let repository = mypy_project("pytest.ini", "[pytest]\naddopts = -q --mypy\n");

    let run = affected_by(repository.path(), MYPY_ONLY_MODULE);

    assert_checker_plugin_runs_all(&run, "pytest.ini", "--mypy");
}

#[test]
fn mypy_option_in_pyproject_addopts_runs_all_tests_of_its_entry() {
    let repository = mypy_project("pyproject.toml", PYPROJECT_WITH_MYPY);

    let run = affected_by(repository.path(), MYPY_ONLY_MODULE);

    assert_checker_plugin_runs_all(&run, "pyproject.toml", "--mypy");
}

#[test]
fn mypy_plugin_option_in_addopts_runs_all_tests_of_its_entry() {
    for addopts in ["-p pytest_mypy", "-ppytest_mypy", "-p=pytest_mypy"] {
        let repository = mypy_project("pytest.ini", &format!("[pytest]\naddopts = {addopts}\n"));

        let run = affected_by(repository.path(), MYPY_ONLY_MODULE);

        assert_checker_plugin_runs_all(&run, "pytest.ini", "-p pytest_mypy");
    }
}

const MYPLUG_ENTRY_POINTS_FILE: &str = "[pytest11]\nmyplug = myplug.plugin\n";
const MYPLUG_SETUP_CFG_WITH_AN_ENTRY_POINTS_FILE: &str =
    "[metadata]\nname = myplug\n\n[options]\npackages = myplug\nentry_points = file: ep.cfg\n";
const MYPLUG_PYPROJECT_WITH_DYNAMIC_ENTRY_POINTS: &str = "[build-system]\nrequires = [\"setuptools\"]\nbuild-backend = \"setuptools.build_meta\"\n\n[project]\nname = \"myplug\"\nversion = \"0.1\"\ndynamic = [\"entry-points\"]\n\n[tool.setuptools]\npackages = [\"myplug\"]\n\n[tool.setuptools.dynamic]\nentry-points = { file = [\"ep.cfg\"] }\n";
const MYPLUG_PYPROJECT_WITH_A_FLIT_TABLE: &str = "[build-system]\nrequires = [\"flit_core\"]\nbuild-backend = \"flit_core.buildapi\"\n\n[tool.flit.metadata]\nmodule = \"myplug\"\nauthor = \"Fixture\"\n\n[tool.flit.entrypoints.pytest11]\nmyplug = \"myplug.plugin\"\n";
const PLUGIN_MODULE: &str = "plugins/myplug/myplug/plugin.py";
const ENTRY_POINTS_FILE: &str = "plugins/myplug/ep.cfg";

fn plugin_tree_with(manifest: (&'static str, &'static str)) -> TempDir {
    repository_with(&[
        ("pytest.ini", EMPTY_PYTEST_INI),
        ("tests/test_root.py", PASSING_TEST),
        ("services/api/pytest.ini", EMPTY_PYTEST_INI),
        ("services/api/tests/test_api.py", API_MODE_TEST),
        manifest,
        (ENTRY_POINTS_FILE, MYPLUG_ENTRY_POINTS_FILE),
        (
            "plugins/myplug/myplug/__init__.py",
            "\"\"\"A synthetic plugin.\"\"\"\n\n__version__ = \"0.1\"\n",
        ),
        (PLUGIN_MODULE, MYPLUG_PLUGIN),
    ])
}

fn assert_each_entry_runs_all_with(run: &PytestRun, reason: &Value) {
    for rootdir in [ROOT, "services/api"] {
        let project = run.project(rootdir);
        assert_eq!(project["runAll"], true, "{}", run.data());
        assert!(
            project["reasons"]
                .as_array()
                .is_some_and(|reasons| reasons.contains(reason)),
            "{project}"
        );
    }
}

#[test]
fn addopts_without_the_mypy_option_keep_the_deselection() {
    let repository = mypy_project(
        "pytest.ini",
        "[pytest]\naddopts = -q -p myplug\npythonpath = .\n",
    );
    write_file(repository.path(), "myplug.py", "X = 1\n");
    commit_all(repository.path(), "add the plugin");

    let run = affected_by(repository.path(), "tests/test_a.py");

    assert_eq!(run.data()["runAll"], false, "{}", run.data());
    assert_eq!(run.project(ROOT)["reasons"], json!([]));
    assert_eq!(run.test_files(ROOT), ["tests/test_a.py"]);
}

#[test]
fn mypy_option_runs_all_tests_of_the_entry_of_its_config_only() {
    let repository = repository_with(&with_file(
        &TWO_PROJECTS,
        API_CONFIG,
        "[pytest]\naddopts = --mypy\n",
    ));

    let run = affected_by(repository.path(), "services/api/app/orders.py");

    assert_eq!(
        run.project("services/api")["reasons"],
        json!([{"kind": "checkerPlugin", "option": "--mypy"}])
    );
    assert_eq!(run.project("services/web")["runAll"], false);
}

#[test]
fn setup_cfg_entry_points_file_runs_all_tests_of_each_entry_for_a_plugin_change() {
    let manifest = "plugins/myplug/setup.cfg";
    let repository = plugin_tree_with((manifest, MYPLUG_SETUP_CFG_WITH_AN_ENTRY_POINTS_FILE));

    let run = affected_by(repository.path(), PLUGIN_MODULE);

    assert_each_entry_runs_all_with(
        &run,
        &json!({"kind": "unreadEntryPoints", "path": manifest}),
    );
}

#[test]
fn pyproject_dynamic_entry_points_run_all_tests_of_each_entry_for_a_plugin_change() {
    let manifest = "plugins/myplug/pyproject.toml";
    let repository = plugin_tree_with((manifest, MYPLUG_PYPROJECT_WITH_DYNAMIC_ENTRY_POINTS));

    let run = affected_by(repository.path(), PLUGIN_MODULE);

    assert_each_entry_runs_all_with(
        &run,
        &json!({"kind": "unreadEntryPoints", "path": manifest}),
    );
}

#[test]
fn change_to_a_referenced_entry_points_file_runs_all_tests_of_each_entry() {
    for manifest in [
        (
            "plugins/myplug/setup.cfg",
            MYPLUG_SETUP_CFG_WITH_AN_ENTRY_POINTS_FILE,
        ),
        (
            "plugins/myplug/pyproject.toml",
            MYPLUG_PYPROJECT_WITH_DYNAMIC_ENTRY_POINTS,
        ),
    ] {
        let repository = plugin_tree_with(manifest);
        write_file(repository.path(), ENTRY_POINTS_FILE, "[pytest11]\n");
        commit_all(repository.path(), "edit the entry points file");

        let run = affected_by(repository.path(), ENTRY_POINTS_FILE);

        assert_each_entry_runs_all_with(
            &run,
            &json!({"kind": "entryPointsChanged", "path": ENTRY_POINTS_FILE}),
        );
    }
}

#[test]
fn setup_cfg_change_that_adds_an_entry_points_file_runs_all_tests_of_each_entry() {
    let manifest = "plugins/myplug/setup.cfg";

    let run = affected_by_a_manifest_edit(
        manifest,
        MYPLUG_SETUP_CFG,
        MYPLUG_SETUP_CFG_WITH_AN_ENTRY_POINTS_FILE,
    );

    assert_each_entry_runs_all_for_the_declaration(&run, manifest);
}

const MYPLUG_SETUP_CFG_WITH_A_SECOND_PYTEST11: &str = "[metadata]\nname = myplug\n\n[options.entry_points]\npytest11 =\n    myplug = myplug.plugin\n\n[entry_points]\npytest11 =\n    other = other.plugin\n";
const MYPLUG_SETUP_CFG_WITH_A_CHANGED_SECOND_PYTEST11: &str = "[metadata]\nname = myplug\n\n[options.entry_points]\npytest11 =\n    myplug = myplug.plugin\n\n[entry_points]\npytest11 =\n    other = another.plugin\n";
const MYPLUG_PYPROJECT_WITH_A_SECOND_PYTEST11: &str = "[project]\nname = \"myplug\"\nversion = \"0.1\"\n\n[project.entry-points.pytest11]\nmyplug = \"myplug.plugin\"\n\n[tool.other]\ngroup = \"pytest11\"\n";

#[test]
fn setup_cfg_with_a_second_pytest11_runs_all_tests_of_each_entry_for_a_plugin_change() {
    let manifest = "plugins/myplug/setup.cfg";
    let repository = plugin_tree_with((manifest, MYPLUG_SETUP_CFG_WITH_A_SECOND_PYTEST11));

    let run = affected_by(repository.path(), PLUGIN_MODULE);

    assert_each_entry_runs_all_with(
        &run,
        &json!({"kind": "unreadEntryPoints", "path": manifest}),
    );
}

#[test]
fn pyproject_with_a_second_pytest11_runs_all_tests_of_each_entry_for_a_plugin_change() {
    let manifest = "plugins/myplug/pyproject.toml";
    let repository = plugin_tree_with((manifest, MYPLUG_PYPROJECT_WITH_A_SECOND_PYTEST11));

    let run = affected_by(repository.path(), PLUGIN_MODULE);

    assert_each_entry_runs_all_with(
        &run,
        &json!({"kind": "unreadEntryPoints", "path": manifest}),
    );
}

#[test]
fn setup_cfg_with_one_read_pytest11_gives_each_entry_the_tests_that_load_the_plugin() {
    let repository = plugin_tree_with((
        "plugins/myplug/setup.cfg",
        MYPLUG_SETUP_CFG_WITH_ENTRY_POINT,
    ));

    let run = affected_by(repository.path(), PLUGIN_MODULE);

    assert_eq!(run.data()["runAll"], false, "{}", run.data());
    assert_eq!(
        run.test_files(ROOT),
        ["services/api/tests/test_api.py", "tests/test_root.py"],
        "{}",
        run.data()
    );
    assert_eq!(
        run.test_files("services/api"),
        ["tests/test_api.py"],
        "{}",
        run.data()
    );
}

#[test]
fn change_to_a_second_pytest11_runs_all_tests_of_each_entry() {
    let manifest = "plugins/myplug/setup.cfg";

    let run = affected_by_a_manifest_edit(
        manifest,
        MYPLUG_SETUP_CFG_WITH_A_SECOND_PYTEST11,
        MYPLUG_SETUP_CFG_WITH_A_CHANGED_SECOND_PYTEST11,
    );

    assert_each_entry_runs_all_for_the_declaration(&run, manifest);
}

#[test]
fn flit_entry_points_give_each_entry_the_tests_that_load_the_plugin() {
    let repository = plugin_tree_with((
        "plugins/myplug/pyproject.toml",
        MYPLUG_PYPROJECT_WITH_A_FLIT_TABLE,
    ));

    let run = affected_by(repository.path(), PLUGIN_MODULE);

    assert_eq!(
        run.test_files(ROOT),
        ["services/api/tests/test_api.py", "tests/test_root.py"],
        "{}",
        run.data()
    );
    assert_eq!(
        run.test_files("services/api"),
        ["tests/test_api.py"],
        "{}",
        run.data()
    );
}
