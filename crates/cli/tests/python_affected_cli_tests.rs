//! `soll affected` on a synthetic Python repository, on a cold and on a warm cache.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const CHANGED_MODULE: &str = "pkg/mod.py";
const IMPORT_STATEMENT_FILES: [(&str, &str); 10] = [
    ("pkg/__init__.py", ""),
    (CHANGED_MODULE, "def value():\n    return 1\n"),
    ("pkg/other.py", "OTHER = 2\n"),
    ("pkg/sub/__init__.py", "from pkg import mod\n"),
    ("pkg/sub/leaf.py", "LEAF = 3\n"),
    (
        "tests/test_direct.py",
        "from pkg.mod import value\n\n\ndef test_value():\n    assert value() == 1\n",
    ),
    (
        "tests/test_from_submodule.py",
        "from pkg import mod\n\n\ndef test_value():\n    assert mod.value() == 1\n",
    ),
    (
        "tests/test_init_chain.py",
        "import pkg.sub.leaf\n\n\ndef test_leaf():\n    assert pkg.sub.leaf.LEAF == 3\n",
    ),
    (
        "tests/test_function_import.py",
        "def test_value():\n    from pkg.mod import value\n\n    assert value() == 1\n",
    ),
    (
        "tests/test_unrelated.py",
        "from pkg import other\n\n\ndef test_other():\n    assert other.OTHER == 2\n",
    ),
];
const AFFECTED_THROUGH_IMPORT_STATEMENTS: [&str; 6] = [
    CHANGED_MODULE,
    "pkg/sub/__init__.py",
    "tests/test_direct.py",
    "tests/test_from_submodule.py",
    "tests/test_function_import.py",
    "tests/test_init_chain.py",
];
const PATCH_TEST: &str = "tests/test_patch.py";
const PATCH_TEST_SOURCE: &str = "from unittest import mock\n\n\ndef test_patch():\n    with mock.patch(\"pkg.mod.value\"):\n        pass\n";
const LATE_TEST: &str = "tests/test_late.py";
const LATE_TEST_SOURCE: &str =
    "import pkg.mod\n\n\ndef test_late():\n    assert pkg.mod.value() == 1\n";
const GRAPH_CACHE_RUNS: usize = 3;
const SYS_PATH_MODULE: &str = "tests/lib/helper.py";
const SYS_PATH_TEST: &str = "tests/test_tool.py";
const SYS_PATH_INSERT: &str = "sys.path.insert(0, str(Path(__file__).parent / \"lib\"))";
const SYS_PATH_APPEND: &str = "sys.path.append(str(Path(__file__).parent / \"lib\"))";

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

fn repository_with_the_patch_test() -> TempDir {
    let mut files = IMPORT_STATEMENT_FILES.to_vec();
    files.push((PATCH_TEST, PATCH_TEST_SOURCE));
    repository_with(&files)
}

fn sorted_with(base: &[&'static str], added: &[&'static str]) -> Vec<&'static str> {
    let mut files = [base, added].concat();
    files.sort_unstable();
    files
}

struct SollRun {
    envelope: Value,
}

impl SollRun {
    fn files(&self) -> Vec<&str> {
        let mut files: Vec<&str> = self.envelope["data"]["files"]
            .as_array()
            .expect("the data has files")
            .iter()
            .filter_map(|entry| entry["path"].as_str())
            .collect();
        files.sort_unstable();
        files
    }

    fn errors(&self) -> &[Value] {
        self.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
    }

    fn facts_cache(&self, counter: &str) -> u64 {
        self.envelope["timing"]["factsCache"][counter]
            .as_u64()
            .unwrap_or(0)
    }

    fn facts_cache_hits(&self) -> u64 {
        self.facts_cache("tier1Hits") + self.facts_cache("tier2Hits")
    }

    fn is_served_from_the_graph_cache(&self) -> bool {
        self.envelope["timing"]["factsCache"].is_null()
    }
}

fn affected_by(repository: &Path, changed: &str) -> SollRun {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    SollRun {
        envelope: serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}")),
    }
}

fn affected_by_the_module(repository: &Path) -> SollRun {
    affected_by(repository, CHANGED_MODULE)
}

fn repository_with_sys_path_edit(edit: &str) -> TempDir {
    let test_source = format!(
        "import sys\nfrom pathlib import Path\n\n{edit}\n\nimport helper\n\n\ndef test_value():\n    assert helper.VALUE == 1\n"
    );
    repository_with(&[
        (SYS_PATH_MODULE, "VALUE = 1\n"),
        (SYS_PATH_TEST, &test_source),
    ])
}

#[test]
fn python_affected_cli_module_change_selects_each_test_that_imports_it() {
    let repository = repository_with_the_patch_test();

    let run = affected_by_the_module(repository.path());

    assert_eq!(
        run.files(),
        sorted_with(&AFFECTED_THROUGH_IMPORT_STATEMENTS, &[PATCH_TEST])
    );
    assert!(run.errors().is_empty(), "{:?}", run.errors());
}

#[test]
fn python_affected_cli_graph_cache_hit_gives_the_same_files() {
    let repository = repository_with(&IMPORT_STATEMENT_FILES);

    let runs: Vec<SollRun> = (0..GRAPH_CACHE_RUNS)
        .map(|_| affected_by_the_module(repository.path()))
        .collect();

    let cold = &runs[0];
    let warm = &runs[GRAPH_CACHE_RUNS - 1];
    assert_eq!(
        cold.facts_cache("misses"),
        IMPORT_STATEMENT_FILES.len() as u64
    );
    assert!(
        warm.is_served_from_the_graph_cache(),
        "{}",
        warm.envelope["timing"]
    );
    for run in &runs {
        assert_eq!(run.files(), AFFECTED_THROUGH_IMPORT_STATEMENTS);
    }
}

#[test]
fn python_affected_cli_facts_cache_hit_keeps_each_edge() {
    let repository = repository_with_the_patch_test();
    let cold = affected_by_the_module(repository.path());
    write_file(repository.path(), LATE_TEST, LATE_TEST_SOURCE);
    commit_all(repository.path(), "add a test");

    let warm = affected_by_the_module(repository.path());

    let cached_files = IMPORT_STATEMENT_FILES.len() as u64 + 1;
    assert_eq!(cold.facts_cache("misses"), cached_files);
    assert_eq!(warm.facts_cache_hits(), cached_files);
    assert_eq!(warm.facts_cache("misses"), 1);
    assert_eq!(
        warm.files(),
        sorted_with(
            &AFFECTED_THROUGH_IMPORT_STATEMENTS,
            &[PATCH_TEST, LATE_TEST]
        )
    );
}

#[test]
fn python_affected_cli_sys_path_insert_directory_is_an_import_root() {
    let repository = repository_with_sys_path_edit(SYS_PATH_INSERT);

    let run = affected_by(repository.path(), SYS_PATH_MODULE);

    assert_eq!(run.files(), [SYS_PATH_MODULE, SYS_PATH_TEST]);
    assert!(run.errors().is_empty(), "{:?}", run.errors());
}

#[test]
fn python_affected_cli_sys_path_append_directory_is_an_import_root() {
    let repository = repository_with_sys_path_edit(SYS_PATH_APPEND);

    let run = affected_by(repository.path(), SYS_PATH_MODULE);

    assert_eq!(run.files(), [SYS_PATH_MODULE, SYS_PATH_TEST]);
    assert!(run.errors().is_empty(), "{:?}", run.errors());
}
