use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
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

fn write_file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent directory")).expect("directories");
    std::fs::write(path, content).expect("a fixture file");
}

const FILES: &[(&str, &str)] = &[
    ("soll.toml", "[resolve]\nfile-relative = true\n"),
    ("src/b.ts", "export const x = 1;\n"),
    (
        "src/a.ts",
        "import { x } from \"./b.js\";\nexport const y = x;\n",
    ),
    (
        "test/a.test.ts",
        "import { y } from \"../src/a.js\";\nconsole.log(y);\n",
    ),
    ("test/x.ts", "export const z = 3;\n"),
    (
        "test/x.test.ts",
        "import { z } from \"./x\";\nconsole.log(z);\n",
    ),
    ("lib/util.ts", "export const u = 4;\n"),
    ("lib/more.ts", "export const m = 5;\n"),
    (
        "test/lib.test.ts",
        "import { u } from \"../lib/util.js\";\nimport { m } from \"../lib/more.js\";\nconsole.log(u, m);\n",
    ),
    ("src/other.ts", "export const other = 2;\n"),
    (
        "test/other.test.ts",
        "import { other } from \"../src/other.js\";\nconsole.log(other);\n",
    ),
];

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in FILES {
        write_file(repository.path(), path, content);
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

fn soll_affected(root: &Path, args: &[&str], ci: bool) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.arg("affected").args(args).current_dir(root);
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    if ci {
        command.env("CI", "true");
    }
    let output = command.output().expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn tests_of(envelope: &Value) -> BTreeSet<String> {
    envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no files: {envelope}"))
        .iter()
        .filter_map(|file| file.as_str().or_else(|| file["path"].as_str()))
        .filter(|path| path.starts_with("test/"))
        .map(str::to_string)
        .collect()
}

fn selected_tests(root: &Path, extra: &[&str], ci: bool) -> BTreeSet<String> {
    let mut args = vec!["--base", "HEAD", "--task", "test"];
    args.extend_from_slice(extra);
    let mut tests = BTreeSet::new();
    for cache in [&[][..], &["--no-cache"][..]] {
        let mut all = args.clone();
        all.extend_from_slice(cache);
        let selected = tests_of(&soll_affected(root, &all, ci));
        if cache.is_empty() {
            tests = selected;
        } else {
            assert_eq!(selected, tests, "the cached and the fresh run differ");
        }
    }
    tests
}

fn set(paths: &[&str]) -> BTreeSet<String> {
    paths.iter().map(|path| (*path).to_string()).collect()
}

#[test]
fn a_modified_file_selects_the_tests_that_reach_it() {
    let root = repository();
    write_file(root.path(), "src/b.ts", "export const x = 3;\n");
    assert_eq!(
        selected_tests(root.path(), &[], false),
        set(&["test/a.test.ts"])
    );
}

#[test]
fn a_staged_file_selects_the_tests_that_reach_it() {
    let root = repository();
    write_file(root.path(), "src/b.ts", "export const x = 3;\n");
    git(root.path(), &["add", "src/b.ts"]);
    assert_eq!(
        selected_tests(root.path(), &[], false),
        set(&["test/a.test.ts"])
    );
}

#[test]
fn a_deleted_file_selects_the_tests_that_reach_it() {
    let root = repository();
    std::fs::remove_file(root.path().join("src/b.ts")).expect("a deletion");
    assert_eq!(
        selected_tests(root.path(), &[], false),
        set(&["test/a.test.ts"])
    );
}

#[test]
fn an_untracked_test_file_selects_itself_with_include_untracked() {
    let root = repository();
    write_file(
        root.path(),
        "test/new.test.ts",
        "import { y } from \"../src/a.js\";\nconsole.log(y);\n",
    );
    assert_eq!(
        selected_tests(root.path(), &["--include-untracked"], false),
        set(&["test/new.test.ts"])
    );
}

#[test]
fn a_committed_change_and_a_modified_file_select_the_tests_of_both() {
    let root = repository();
    write_file(root.path(), "src/other.ts", "export const other = 5;\n");
    git(root.path(), &["commit", "--quiet", "-am", "other"]);
    write_file(root.path(), "src/b.ts", "export const x = 3;\n");
    let mut args = vec!["--base", "HEAD~1", "--task", "test"];
    args.push("--no-cache");
    assert_eq!(
        tests_of(&soll_affected(root.path(), &args, false)),
        set(&["test/a.test.ts", "test/other.test.ts"])
    );
}

#[test]
fn a_modified_file_in_ci_keeps_the_committed_selection() {
    let root = repository();
    write_file(root.path(), "src/b.ts", "export const x = 3;\n");
    assert_eq!(selected_tests(root.path(), &[], true), set(&[]));
}

fn selected_tests_without_base(root: &Path, ci: bool) -> BTreeSet<String> {
    let mut tests = BTreeSet::new();
    for cache in [&[][..], &["--no-cache"][..]] {
        let mut args = vec!["--task", "test"];
        args.extend_from_slice(cache);
        let selected = tests_of(&soll_affected(root, &args, ci));
        if cache.is_empty() {
            tests = selected;
        } else {
            assert_eq!(selected, tests, "the cached and the fresh run differ");
        }
    }
    tests
}

#[test]
fn a_modified_file_without_base_selects_the_tests_that_reach_it() {
    let root = repository();
    write_file(root.path(), "src/b.ts", "export const x = 3;\n");
    assert_eq!(
        selected_tests_without_base(root.path(), false),
        set(&["test/a.test.ts"])
    );
}

#[test]
fn a_deleted_file_without_base_selects_the_tests_that_reach_it() {
    let root = repository();
    std::fs::remove_file(root.path().join("src/b.ts")).expect("a deletion");
    assert_eq!(
        selected_tests_without_base(root.path(), false),
        set(&["test/a.test.ts"])
    );
}

#[test]
fn an_untracked_test_file_without_base_selects_itself() {
    let root = repository();
    write_file(
        root.path(),
        "test/new.test.ts",
        "import { y } from \"../src/a.js\";\nconsole.log(y);\n",
    );
    assert_eq!(
        selected_tests_without_base(root.path(), false),
        set(&["test/new.test.ts"])
    );
}

#[test]
fn a_modified_file_without_base_in_ci_selects_nothing() {
    let root = repository();
    write_file(root.path(), "src/b.ts", "export const x = 3;\n");
    assert_eq!(selected_tests_without_base(root.path(), true), set(&[]));
}

fn warm_cache(root: &Path) {
    soll_affected(root, &["--base", "HEAD", "--task", "test"], false);
}

fn selected_after_warm_run(
    root: &Path,
    change: impl Fn(&Path),
) -> (BTreeSet<String>, BTreeSet<String>) {
    warm_cache(root);
    change(root);
    let warm = tests_of(&soll_affected(
        root,
        &["--base", "HEAD", "--task", "test"],
        false,
    ));
    let cold = tests_of(&soll_affected(
        root,
        &["--base", "HEAD", "--task", "test", "--no-cache"],
        false,
    ));
    (warm, cold)
}

fn assert_selected_warm_and_cold(change: impl Fn(&Path), expected: &[&str]) {
    let root = repository();
    let (warm, cold) = selected_after_warm_run(root.path(), change);
    assert_eq!(warm, set(expected), "the run with a warm cache");
    assert_eq!(cold, set(expected), "the run without a cache");
}

#[test]
fn a_deleted_file_with_a_plain_relative_import_selects_its_test() {
    assert_selected_warm_and_cold(
        |root| std::fs::remove_file(root.join("test/x.ts")).expect("a deletion"),
        &["test/x.test.ts"],
    );
}

#[test]
fn a_renamed_file_selects_the_tests_that_reach_the_old_name() {
    assert_selected_warm_and_cold(
        |root| std::fs::rename(root.join("src/b.ts"), root.join("src/c.ts")).expect("a rename"),
        &["test/a.test.ts"],
    );
}

#[test]
fn a_staged_rename_selects_the_tests_that_reach_the_old_name() {
    assert_selected_warm_and_cold(
        |root| git(root, &["mv", "src/b.ts", "src/c.ts"]),
        &["test/a.test.ts"],
    );
}

#[test]
fn a_renamed_file_with_a_plain_relative_import_selects_its_test() {
    assert_selected_warm_and_cold(
        |root| std::fs::rename(root.join("test/x.ts"), root.join("test/y.ts")).expect("a rename"),
        &["test/x.test.ts"],
    );
}

#[test]
fn a_deleted_folder_selects_the_tests_that_reach_it() {
    assert_selected_warm_and_cold(
        |root| std::fs::remove_dir_all(root.join("lib")).expect("a deletion"),
        &["test/lib.test.ts"],
    );
}

#[test]
fn a_staged_folder_deletion_selects_the_tests_that_reach_it() {
    assert_selected_warm_and_cold(
        |root| git(root, &["rm", "--quiet", "-r", "lib"]),
        &["test/lib.test.ts"],
    );
}
