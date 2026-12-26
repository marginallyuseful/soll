use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

fn git_command(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid");
    command
}

fn git(root: &Path, args: &[&str]) {
    let output = git_command(root, args).output().expect("git runs");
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

fn append_file(root: &Path, relative: &str, content: &str) {
    let mut text = std::fs::read_to_string(root.join(relative)).expect("a fixture file");
    text.push_str(content);
    std::fs::write(root.join(relative), text).expect("a fixture file");
}

fn scratch() -> TempDir {
    TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory")
}

fn commit_all(root: &Path, message: &str) {
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", message]);
}

fn run_with(root: &Path, task: &[&str], args: &[&str], extra_env: &[(&str, &str)]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command
        .arg("affected")
        .args(task)
        .args(["--no-cache"])
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    for (name, value) in extra_env {
        command.env(name, value);
    }
    command.output().expect("soll runs")
}

const TASKS: &[&[&str]] = &[&["--task", "test"], &[]];

fn selected(output: &Output) -> Vec<String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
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

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn app_repository(root: &Path) {
    write_file(root, "src/shared.ts", "export const s = 1;\n");
    write_file(
        root,
        "test/v.test.ts",
        "import { x } from \"../vendor/x.js\";\nconsole.log(x);\n",
    );
    git(root, &["init", "--quiet", "-b", "main"]);
}

fn donor_repository(root: &Path) {
    write_file(
        root,
        "x.ts",
        "export { s as x } from \"../src/shared.js\";\n",
    );
    git(root, &["init", "--quiet", "-b", "main"]);
    commit_all(root, "donor");
}

fn assert_selects(output: &Output, expected: &str, label: &str) {
    assert!(
        selected(output).iter().any(|path| path == expected),
        "{label}: expected {expected}, got {:?}; stderr: {}",
        selected(output),
        stderr(output)
    );
}

fn committed_change_through_nested_checkout(use_submodule: bool) {
    let donor = scratch();
    donor_repository(donor.path());
    let parent = scratch();
    app_repository(parent.path());
    commit_all(parent.path(), "base");
    if use_submodule {
        let url = donor.path().to_str().expect("a path").to_string();
        git(
            parent.path(),
            &["submodule", "--quiet", "add", &url, "vendor"],
        );
        commit_all(parent.path(), "submodule");
    } else {
        let url = donor.path().to_str().expect("a path").to_string();
        git(parent.path(), &["clone", "--quiet", &url, "vendor"]);
    }
    append_file(parent.path(), "src/shared.ts", "export const t = 2;\n");
    git(parent.path(), &["add", "src/shared.ts"]);
    git(parent.path(), &["commit", "--quiet", "-m", "change"]);
    for task in TASKS {
        let args = ["--base", "HEAD~1", "--include-untracked"];
        let output = run_with(parent.path(), task, &args, &[]);
        assert_selects(&output, "test/v.test.ts", &format!("{task:?} {args:?}"));
        assert_selects(&output, "vendor/x.ts", &format!("{task:?} {args:?}"));
    }
}

#[test]
fn a_committed_change_selects_a_test_that_reaches_it_through_a_submodule() {
    committed_change_through_nested_checkout(true);
}

#[test]
fn a_committed_change_selects_a_test_that_reaches_it_through_a_nested_repository() {
    committed_change_through_nested_checkout(false);
}

#[test]
fn a_failing_git_status_fails_the_run() {
    let root = scratch();
    write_file(root.path(), "src/a.ts", "export const a = 1;\n");
    write_file(
        root.path(),
        "test/a.test.ts",
        "import { a } from \"../src/a.js\";\nconsole.log(a);\n",
    );
    git(root.path(), &["init", "--quiet", "-b", "main"]);
    commit_all(root.path(), "base");
    append_file(root.path(), "src/a.ts", "export const b = 2;\n");
    let env = [("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")];
    for task in TASKS {
        let output = run_with(root.path(), task, &[], &env);
        assert!(
            !output.status.success(),
            "{task:?}: the run must fail; stdout: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            stderr(&output)
        );
        assert!(text.contains("git status failed"), "{task:?}: {text}");
    }
}

#[test]
fn a_path_added_to_the_index_and_then_moved_does_not_fail_the_run() {
    let root = scratch();
    write_file(root.path(), "src/a.ts", "export const a = 1;\n");
    write_file(
        root.path(),
        "test/a.test.ts",
        "import { a } from \"../src/a.js\";\nconsole.log(a);\n",
    );
    git(root.path(), &["init", "--quiet", "-b", "main"]);
    commit_all(root.path(), "base");
    append_file(root.path(), "src/a.ts", "export const b = 2;\n");
    write_file(root.path(), "src/new.ts", "export const n = 1;\n");
    git(root.path(), &["add", "src/new.ts"]);
    std::fs::rename(
        root.path().join("src/new.ts"),
        root.path().join("src/other.ts"),
    )
    .expect("a move");
    for task in TASKS {
        for args in [&[][..], &["--base", "HEAD"][..]] {
            let output = run_with(root.path(), task, args, &[]);
            assert!(
                output.status.success(),
                "{task:?} {args:?}: exit {:?}; stderr: {}",
                output.status.code(),
                stderr(&output)
            );
            assert_selects(&output, "test/a.test.ts", &format!("{task:?} {args:?}"));
        }
    }
}

#[test]
fn an_uncommitted_edit_in_a_submodule_selects_the_tests_that_reach_it() {
    let donor = scratch();
    donor_repository(donor.path());
    let parent = scratch();
    app_repository(parent.path());
    commit_all(parent.path(), "base");
    let url = donor.path().to_str().expect("a path").to_string();
    git(
        parent.path(),
        &["submodule", "--quiet", "add", &url, "vendor"],
    );
    commit_all(parent.path(), "submodule");
    append_file(parent.path(), "vendor/x.ts", "export const y = 2;\n");
    for task in TASKS {
        for args in [&[][..], &["--base", "HEAD", "--include-untracked"][..]] {
            let output = run_with(parent.path(), task, args, &[]);
            assert_selects(&output, "test/v.test.ts", &format!("{task:?} {args:?}"));
        }
    }
}

#[test]
fn the_no_commit_message_needs_a_run_on_the_working_tree_and_no_commit() {
    let root = scratch();
    write_file(root.path(), "src/a.ts", "export const a = 1;\n");
    write_file(
        root.path(),
        "test/a.test.ts",
        "import { a } from \"../src/a.js\";\nconsole.log(a);\n",
    );
    git(root.path(), &["init", "--quiet", "-b", "main"]);
    git(root.path(), &["add", "--all"]);
    for task in TASKS {
        let output = run_with(root.path(), task, &[], &[]);
        assert!(
            stderr(&output).contains("repository has no commit"),
            "a run on the working tree of a repository without a commit: {}",
            stderr(&output)
        );
        for args in [
            &["--changed", "src/a.ts"][..],
            &["--files", "src/a.ts", "test/a.test.ts"][..],
        ] {
            let output = run_with(root.path(), task, args, &[]);
            assert!(
                !stderr(&output).contains("no commit"),
                "{task:?} {args:?}: {}",
                stderr(&output)
            );
        }
    }
}

fn committed_change_repository() -> TempDir {
    let root = scratch();
    write_file(root.path(), "src/a.ts", "export const a = 1;\n");
    write_file(
        root.path(),
        "test/a.test.ts",
        "import { a } from \"../src/a.js\";\nconsole.log(a);\n",
    );
    git(root.path(), &["init", "--quiet", "-b", "main"]);
    commit_all(root.path(), "base");
    append_file(root.path(), "src/a.ts", "export const b = 2;\n");
    commit_all(root.path(), "change");
    root
}

fn warning_codes(output: &Output) -> Vec<String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout).expect("a JSON envelope");
    envelope["warnings"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|warning| warning["code"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn assert_continues_with_warning(root: &Path, extra_env: &[(&str, &str)], label: &str) {
    for task in TASKS {
        let output = run_with(root, task, &["--base", "HEAD~1"], extra_env);
        assert!(
            output.status.success(),
            "{label} {task:?}: exit {:?}; stderr: {}",
            output.status.code(),
            stderr(&output)
        );
        assert_selects(&output, "test/a.test.ts", &format!("{label} {task:?}"));
        assert!(
            warning_codes(&output).contains(&"WORKING_TREE_UNKNOWN".to_string()),
            "{label} {task:?}: no warning in {}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert!(
            stderr(&output).contains("git status"),
            "{label} {task:?}: no visible warning: {}",
            stderr(&output)
        );
        let without = run_with(root, task, &[], extra_env);
        assert!(
            !without.status.success(),
            "{label} {task:?}: a run without a base must fail"
        );
    }
}

#[test]
fn a_dubious_owner_does_not_stop_a_run_with_a_base() {
    let root = committed_change_repository();
    let env = [("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")];
    assert_continues_with_warning(root.path(), &env, "dubious owner");
}

#[test]
fn a_bad_status_setting_does_not_stop_a_run_with_a_base() {
    let root = committed_change_repository();
    git(root.path(), &["config", "status.relativePaths", "notabool"]);
    assert_continues_with_warning(root.path(), &[], "bad setting");
}

#[test]
fn a_missing_git_program_does_not_stop_a_run_with_a_base() {
    let root = committed_change_repository();
    let empty = scratch();
    let path = empty.path().to_str().expect("a path");
    assert_continues_with_warning(root.path(), &[("PATH", path)], "no git program");
}

fn repository_with_submodule() -> (TempDir, TempDir) {
    let donor = scratch();
    donor_repository(donor.path());
    let parent = scratch();
    app_repository(parent.path());
    commit_all(parent.path(), "base");
    let url = donor.path().to_str().expect("a path").to_string();
    git(
        parent.path(),
        &["submodule", "--quiet", "add", &url, "vendor"],
    );
    commit_all(parent.path(), "submodule");
    append_file(parent.path(), "src/shared.ts", "export const t = 2;\n");
    commit_all(parent.path(), "change");
    (parent, donor)
}

#[test]
fn a_broken_submodule_does_not_stop_a_run_with_a_base() {
    let (parent, _donor) = repository_with_submodule();
    std::fs::write(parent.path().join("vendor/.git"), "gitdir: ../missing\n").expect("a file");
    for task in TASKS {
        let output = run_with(parent.path(), task, &["--base", "HEAD~1"], &[]);
        assert!(
            output.status.success(),
            "dangling .git file {task:?}: exit {:?}; stderr: {}",
            output.status.code(),
            stderr(&output)
        );
        assert_selects(&output, "src/shared.ts", &format!("{task:?}"));
        assert!(warning_codes(&output).contains(&"WORKING_TREE_UNKNOWN".to_string()));
        let without = run_with(parent.path(), task, &[], &[]);
        assert!(!without.status.success(), "{task:?}: no base must fail");
    }
}

#[test]
fn a_corrupt_submodule_index_does_not_stop_a_run_with_a_base() {
    let (parent, _donor) = repository_with_submodule();
    let git_dir = parent.path().join(".git/modules/vendor");
    std::fs::write(git_dir.join("index"), "not an index").expect("a file");
    for task in TASKS {
        let output = run_with(parent.path(), task, &["--base", "HEAD~1"], &[]);
        assert!(
            output.status.success(),
            "corrupt index {task:?}: exit {:?}; stderr: {}",
            output.status.code(),
            stderr(&output)
        );
        assert_selects(&output, "src/shared.ts", &format!("{task:?}"));
        assert!(warning_codes(&output).contains(&"WORKING_TREE_UNKNOWN".to_string()));
    }
}

fn two_file_repository() -> TempDir {
    let root = scratch();
    for name in ["a", "b"] {
        write_file(
            root.path(),
            &format!("src/{name}.ts"),
            &format!("export const {name} = 1;\n"),
        );
        write_file(
            root.path(),
            &format!("test/{name}.test.ts"),
            &format!("import {{ {name} }} from \"../src/{name}.js\";\nconsole.log({name});\n"),
        );
    }
    git(root.path(), &["init", "--quiet", "-b", "main"]);
    commit_all(root.path(), "base");
    root
}

#[test]
fn an_intent_to_add_path_that_is_moved_does_not_stop_the_run() {
    let root = two_file_repository();
    append_file(root.path(), "src/a.ts", "export const c = 2;\n");
    write_file(root.path(), "src/n.ts", "export const n = 1;\n");
    git(root.path(), &["add", "-N", "src/n.ts"]);
    std::fs::rename(root.path().join("src/n.ts"), root.path().join("src/o.ts")).expect("a move");
    for task in TASKS {
        for args in [&[][..], &["--base", "HEAD"][..]] {
            let output = run_with(root.path(), task, args, &[]);
            assert!(
                output.status.success(),
                "{task:?} {args:?}: exit {:?}; stderr: {}",
                output.status.code(),
                stderr(&output)
            );
            assert_selects(&output, "test/a.test.ts", &format!("{task:?} {args:?}"));
        }
    }
}

#[test]
fn a_deleted_path_that_exists_in_head_stays_in_the_changed_set() {
    let root = two_file_repository();
    std::fs::remove_file(root.path().join("src/b.ts")).expect("a delete");
    for task in TASKS {
        for args in [&[][..], &["--base", "HEAD"][..]] {
            let output = run_with(root.path(), task, args, &[]);
            assert!(
                output.status.success(),
                "{task:?} {args:?}: exit {:?}; stderr: {}",
                output.status.code(),
                stderr(&output)
            );
            assert_selects(&output, "test/b.test.ts", &format!("{task:?} {args:?}"));
        }
    }
}

#[test]
fn a_deleted_path_that_exists_in_the_base_tree_stays_in_the_changed_set() {
    let root = two_file_repository();
    git(root.path(), &["rm", "--quiet", "src/b.ts"]);
    git(root.path(), &["commit", "--quiet", "-m", "remove"]);
    write_file(root.path(), "src/b.ts", "export const b = 1;\n");
    git(root.path(), &["add", "-N", "src/b.ts"]);
    std::fs::remove_file(root.path().join("src/b.ts")).expect("a delete");
    for task in TASKS {
        let output = run_with(root.path(), task, &["--base", "HEAD~1"], &[]);
        assert!(
            output.status.success(),
            "{task:?}: exit {:?}; stderr: {}",
            output.status.code(),
            stderr(&output)
        );
        assert_selects(&output, "test/b.test.ts", &format!("{task:?}"));
    }
}

#[test]
fn a_removed_submodule_does_not_stop_the_run() {
    for remove_with_git in [true, false] {
        let donor = scratch();
        donor_repository(donor.path());
        let parent = scratch();
        write_file(parent.path(), "src/shared.ts", "export const s = 1;\n");
        write_file(
            parent.path(),
            "test/o.test.ts",
            "import { s } from \"../src/shared.js\";\nconsole.log(s);\n",
        );
        git(parent.path(), &["init", "--quiet", "-b", "main"]);
        commit_all(parent.path(), "base");
        let url = donor.path().to_str().expect("a path").to_string();
        git(
            parent.path(),
            &["submodule", "--quiet", "add", &url, "vendor"],
        );
        commit_all(parent.path(), "submodule");
        if remove_with_git {
            git(parent.path(), &["rm", "--quiet", "-f", "vendor"]);
        } else {
            std::fs::remove_dir_all(parent.path().join("vendor")).expect("a delete");
        }
        for task in TASKS {
            for args in [&[][..], &["--base", "HEAD"][..]] {
                let output = run_with(parent.path(), task, args, &[]);
                assert!(
                    output.status.success(),
                    "{remove_with_git} {task:?} {args:?}: exit {:?}; stderr: {} stdout: {}",
                    output.status.code(),
                    stderr(&output),
                    String::from_utf8_lossy(&output.stdout)
                );
                assert!(
                    warning_codes(&output).contains(&"SUBMODULE_REMOVED".to_string()),
                    "{remove_with_git} {task:?} {args:?}: no warning in {}",
                    String::from_utf8_lossy(&output.stdout)
                );
            }
        }
    }
}

#[test]
fn a_git_dir_variable_does_not_stop_the_status_of_a_dirty_submodule() {
    let (parent, _donor) = repository_with_submodule();
    append_file(parent.path(), "vendor/x.ts", "export const y = 2;\n");
    let git_dir = parent.path().join(".git");
    let git_dir = git_dir.to_str().expect("a path");
    let work_tree = parent.path().to_str().expect("a path");
    let env = [("GIT_DIR", git_dir), ("GIT_WORK_TREE", work_tree)];
    for task in TASKS {
        let output = run_with(parent.path(), task, &[], &env);
        assert!(
            output.status.success(),
            "{task:?}: exit {:?}; stderr: {}",
            output.status.code(),
            stderr(&output)
        );
        assert_selects(&output, "test/v.test.ts", &format!("{task:?}"));
    }
}

#[cfg(unix)]
#[test]
fn a_changed_file_with_a_name_that_is_not_utf8_does_not_stop_the_run() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let root = two_file_repository();
    let name = OsStr::from_bytes(b"src/caf\xe9.ts");
    std::fs::write(root.path().join(name), "export const c = 1;\n").expect("a file");
    git(root.path(), &["add", "--all"]);
    git(root.path(), &["commit", "--quiet", "-m", "odd name"]);
    std::fs::write(root.path().join(name), "export const c = 2;\n").expect("a file");
    for task in TASKS {
        for args in [&[][..], &["--base", "HEAD"][..]] {
            let output = run_with(root.path(), task, args, &[]);
            assert!(
                output.status.success(),
                "{task:?} {args:?}: exit {:?}; stderr: {}",
                output.status.code(),
                stderr(&output)
            );
        }
    }
}
