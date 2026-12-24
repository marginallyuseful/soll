use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use soll_core::vfs::OsFs;
use soll_jni::SollJni;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

const FILES: &[(&str, &str)] = &[
    ("soll.toml", "[resolve]\nfile-relative = true\n"),
    ("README.md", "# fixture\n"),
    ("src/b.ts", "export const x = 1;\n"),
    (
        "src/a.ts",
        "import { x } from \"./b.js\";\nexport const y = x;\n",
    ),
    (
        "test/a.test.ts",
        "import { y } from \"../src/a.js\";\nconsole.log(y);\n",
    ),
    ("src/unused.ts", "export const unused = 1;\n"),
    ("src/other.ts", "export const other = 2;\n"),
    (
        "test/other.test.ts",
        "import { other } from \"../src/other.js\";\nconsole.log(other);\n",
    ),
];

const SOURCES: &[&str] = &[
    "src/a.ts",
    "src/b.ts",
    "src/other.ts",
    "src/unused.ts",
    "test/a.test.ts",
    "test/other.test.ts",
];

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in FILES {
        let full = repository.path().join(path);
        std::fs::create_dir_all(full.parent().expect("a parent")).expect("directories");
        std::fs::write(full, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

fn root_of(repository: &TempDir) -> String {
    repository.path().to_string_lossy().into_owned()
}

fn present_sources(repository: &TempDir) -> Vec<String> {
    SOURCES
        .iter()
        .filter(|path| repository.path().join(path).exists())
        .map(|path| repository.path().join(path).to_string_lossy().into_owned())
        .collect()
}

fn build(repository: &TempDir) -> SollJni {
    SollJni::build(&root_of(repository), &present_sources(repository), &OsFs)
        .expect("the graph builds")
        .0
}

fn affected(inner: &SollJni, changed: &str) -> BTreeSet<String> {
    inner
        .get_affected_files(&[changed.to_string()], soll_graph::SelectionTask::Test)
        .affected_files
        .into_iter()
        .map(|file| file.path)
        .collect()
}

fn set(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| (*path).to_string()).collect()
}

fn all_sources_present(repository: &TempDir) -> BTreeSet<String> {
    SOURCES
        .iter()
        .filter(|path| repository.path().join(path).exists())
        .map(|path| (*path).to_string())
        .collect()
}

#[test]
fn an_edited_file_selects_its_importers() {
    let repository = repository();
    std::fs::write(repository.path().join("src/b.ts"), "export const x = 2;\n").expect("an edit");
    let inner = build(&repository);
    assert_eq!(
        affected(&inner, "src/b.ts"),
        set(&["src/a.ts", "src/b.ts", "test/a.test.ts"])
    );
}

#[test]
fn an_uncommitted_deleted_file_selects_its_importers() {
    let repository = repository();
    git(repository.path(), &["rm", "--quiet", "src/b.ts"]);
    let inner = build(&repository);
    assert_eq!(
        affected(&inner, "src/b.ts"),
        set(&["src/a.ts", "test/a.test.ts"])
    );
}

#[test]
fn a_committed_deleted_file_selects_its_importers() {
    let repository = repository();
    git(repository.path(), &["rm", "--quiet", "src/b.ts"]);
    git(repository.path(), &["commit", "--quiet", "-m", "delete"]);
    let inner = build(&repository);
    assert_eq!(
        affected(&inner, "src/b.ts"),
        set(&["src/a.ts", "test/a.test.ts"])
    );
}

#[test]
fn a_deleted_file_given_by_an_absolute_path_selects_its_importers() {
    let repository = repository();
    git(repository.path(), &["rm", "--quiet", "src/b.ts"]);
    let inner = build(&repository);
    let absolute = repository.path().join("src/b.ts");
    assert_eq!(
        affected(&inner, &absolute.to_string_lossy()),
        set(&["src/a.ts", "test/a.test.ts"])
    );
}

#[test]
fn a_deleted_file_selects_the_tests_that_depend_on_it() {
    let repository = repository();
    git(repository.path(), &["rm", "--quiet", "src/b.ts"]);
    let inner = build(&repository);
    let tests: Vec<String> = ["test/a.test.ts", "test/other.test.ts"]
        .iter()
        .map(|path| (*path).to_string())
        .collect();
    let selected = inner
        .get_affected_tests(&["src/b.ts".to_string()], &tests)
        .affected_tests;
    assert_eq!(selected, vec!["test/a.test.ts".to_string()]);
}

#[test]
fn a_deleted_file_that_nothing_imports_and_that_the_revision_has_selects_nothing() {
    let repository = repository();
    git(repository.path(), &["rm", "--quiet", "src/unused.ts"]);
    let inner = build(&repository);
    assert_eq!(affected(&inner, "src/unused.ts"), set(&[]));
}

#[test]
fn a_changed_path_with_no_file_no_content_and_no_importer_selects_every_file() {
    let repository = repository();
    let inner = build(&repository);
    assert_eq!(
        affected(&inner, "src/ghost.ts"),
        all_sources_present(&repository)
    );
}

#[test]
fn a_changed_path_with_no_file_no_content_and_no_importer_selects_every_test() {
    let repository = repository();
    let inner = build(&repository);
    let tests: Vec<String> = ["test/a.test.ts", "test/other.test.ts"]
        .iter()
        .map(|path| (*path).to_string())
        .collect();
    let selected = inner
        .get_affected_tests(&["src/ghost.ts".to_string()], &tests)
        .affected_tests;
    assert_eq!(selected, tests);
}

#[test]
fn a_changed_file_on_disk_that_is_not_in_the_graph_selects_nothing() {
    let repository = repository();
    let inner = build(&repository);
    assert_eq!(affected(&inner, "README.md"), set(&[]));
}
