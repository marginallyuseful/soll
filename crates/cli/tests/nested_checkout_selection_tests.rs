use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "protocol.file.allow=always"])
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

fn scratch() -> TempDir {
    TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory")
}

fn committed_repository(root: &Path) {
    write_file(root, "src/a.ts", "export const a = 1;\n");
    write_file(
        root,
        "test/a.test.ts",
        "import { a } from \"../src/a.js\";\nconsole.log(a);\n",
    );
    write_file(
        root,
        "test/vendored.test.ts",
        "import { x } from \"../vendor/lib/x.js\";\nconsole.log(x);\n",
    );
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "fixture"]);
}

fn donor_repository(root: &Path) {
    write_file(root, "lib/x.ts", "export const x = 1;\n");
    write_file(
        root,
        "lib/x.test.ts",
        "import { x } from \"./x.js\";\nconsole.log(x);\n",
    );
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "donor"]);
}

fn with_submodule() -> (TempDir, TempDir) {
    let donor = scratch();
    donor_repository(donor.path());
    let parent = scratch();
    committed_repository(parent.path());
    let url = donor.path().to_str().expect("a path").to_string();
    git(
        parent.path(),
        &["submodule", "--quiet", "add", &url, "vendor"],
    );
    git(parent.path(), &["commit", "--quiet", "-m", "submodule"]);
    (parent, donor)
}

fn with_nested_repository() -> TempDir {
    let parent = scratch();
    committed_repository(parent.path());
    std::fs::create_dir_all(parent.path().join("vendor")).expect("directory");
    donor_repository(&parent.path().join("vendor"));
    parent
}

fn with_nested_worktree() -> TempDir {
    let parent = scratch();
    committed_repository(parent.path());
    git(
        parent.path(),
        &["worktree", "add", "--quiet", "--detach", "vendor", "HEAD"],
    );
    write_file(parent.path(), "vendor/lib/x.ts", "export const x = 1;\n");
    write_file(
        parent.path(),
        "vendor/lib/x.test.ts",
        "import { x } from \"./x.js\";\nconsole.log(x);\n",
    );
    parent
}

fn run_affected(root: &Path, args: &[&str]) -> (Value, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command
        .arg("affected")
        .args(["--task", "test", "--no-cache"])
        .args(args)
        .current_dir(root);
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    let output = command.output().expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    (
        envelope,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn selected_tests(envelope: &Value) -> Vec<String> {
    let mut tests = selected(envelope);
    tests.retain(|path| path.ends_with(".test.ts"));
    tests
}

fn selected(envelope: &Value) -> Vec<String> {
    let mut paths: Vec<String> = envelope["data"]["files"]
        .as_array()
        .unwrap_or_else(|| panic!("the envelope has no files: {envelope}"))
        .iter()
        .filter_map(|file| file.as_str().or_else(|| file["path"].as_str()))
        .map(str::to_string)
        .collect();
    paths.sort();
    paths
}

const RUNS: &[(&str, &[&str])] = &[
    ("without a base", &[]),
    ("with --base HEAD", &["--base", "HEAD"]),
    (
        "with --base HEAD --include-untracked",
        &["--base", "HEAD", "--include-untracked"],
    ),
];

fn assert_clean_tree_selects_nothing(root: &Path) {
    for (label, args) in RUNS {
        let (envelope, stderr) = run_affected(root, args);
        assert_eq!(
            selected(&envelope),
            Vec::<String>::new(),
            "a clean tree {label}: {stderr}"
        );
    }
}

#[test]
fn a_clean_tree_with_a_submodule_selects_nothing() {
    let (parent, _donor) = with_submodule();
    assert_clean_tree_selects_nothing(parent.path());
}

#[test]
fn a_clean_tree_with_a_nested_repository_selects_nothing() {
    let parent = with_nested_repository();
    assert_clean_tree_selects_nothing(parent.path());
}

#[test]
fn a_clean_tree_with_a_nested_worktree_selects_nothing() {
    let parent = with_nested_worktree();
    assert_clean_tree_selects_nothing(parent.path());
}

#[test]
fn a_change_next_to_a_nested_repository_still_selects_its_test() {
    let parent = with_nested_repository();
    write_file(parent.path(), "src/a.ts", "export const a = 2;\n");
    for (label, args) in RUNS {
        let (envelope, stderr) = run_affected(parent.path(), args);
        assert_eq!(
            selected_tests(&envelope),
            vec!["test/a.test.ts".to_string()],
            "{label}: {stderr}"
        );
    }
}

#[test]
fn a_base_run_counts_the_untracked_files_that_it_leaves_out() {
    let parent = scratch();
    committed_repository(parent.path());
    write_file(
        parent.path(),
        "test/new.test.ts",
        "import { a } from \"../src/a.js\";\nconsole.log(a);\n",
    );
    write_file(parent.path(), "notes.txt", "notes\n");

    let (tracked, tracked_stderr) = run_affected(parent.path(), &["--base", "HEAD"]);
    assert_eq!(
        selected_tests(&tracked),
        Vec::<String>::new(),
        "{tracked_stderr}"
    );
    assert!(
        tracked_stderr.contains("untracked files left out of the changed set: 2"),
        "{tracked_stderr}"
    );
    assert!(
        tracked_stderr.contains("--include-untracked"),
        "{tracked_stderr}"
    );

    let (all, all_stderr) = run_affected(parent.path(), &["--base", "HEAD", "--include-untracked"]);
    assert_eq!(
        selected_tests(&all),
        vec!["test/new.test.ts".to_string()],
        "{all_stderr}"
    );
    assert!(!all_stderr.contains("left out"), "{all_stderr}");
}

#[test]
fn a_base_run_without_untracked_files_prints_no_count() {
    let parent = scratch();
    committed_repository(parent.path());
    let (_, stderr) = run_affected(parent.path(), &["--base", "HEAD"]);
    assert!(!stderr.contains("left out"), "{stderr}");
}

#[test]
fn a_repository_without_a_commit_prints_a_message() {
    let parent = scratch();
    write_file(parent.path(), "src/a.ts", "export const a = 1;\n");
    git(parent.path(), &["init", "--quiet"]);
    let (_, stderr) = run_affected(parent.path(), &[]);
    assert!(stderr.contains("repository has no commit"), "{stderr}");
}
