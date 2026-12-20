use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const SHARED_IMPORT_A: &str = "import { shared } from '../../lib/shared';\nshared;\n";
const SHARED_IMPORT_B: &str = "import { shared } from '../../../lib/shared';\nshared;\n";
const SHARED_IMPORT_TOP: &str = "import { shared } from '../lib/shared';\nshared;\n";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn init_bazel_repo(extra_files: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);

    let base_files = [
        ("MODULE.bazel", "module(name = \"repo\")\n"),
        ("lib/shared.ts", "export const shared = 1;\n"),
        ("lib/unused.ts", "export const unused = 1;\n"),
        ("pkg/a/BUILD.bazel", "# targets\n"),
        ("pkg/a/a.test.ts", SHARED_IMPORT_A),
        ("pkg/a/a2.spec.ts", SHARED_IMPORT_A),
        ("pkg/b/BUILD", "# targets\n"),
        ("pkg/b/sub/b_test.js", SHARED_IMPORT_B),
        ("pkg/c/BUILD", "# targets\n"),
        ("pkg/c/c.test.ts", "export const c = 1;\n"),
    ];
    for (path, content) in base_files.iter().chain(extra_files) {
        write_file(root, path, content);
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    git(root, &["tag", "baseline"]);
    dir
}

fn commit_change(root: &Path, relative: &str, content: &str) {
    write_file(root, relative, content);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "change"]);
}

fn run_labels(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--no-cache",
            "--base",
            "baseline",
            "--format",
            "bazel-labels",
        ])
        .current_dir(root)
        .output()
        .expect("spawn soll binary")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn bazel_labels_name_the_package_of_each_affected_test_file_once_and_sorted() {
    let repo = init_bazel_repo(&[]);
    commit_change(repo.path(), "lib/shared.ts", "export const shared = 2;\n");

    let output = run_labels(repo.path());

    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "//pkg/a:all\n//pkg/b:all\n");
    assert_eq!(stderr_of(&output), "");
}

#[test]
fn bazel_labels_use_the_root_label_for_a_test_file_in_the_root_package() {
    let repo = init_bazel_repo(&[
        ("BUILD.bazel", "# targets\n"),
        (
            "root.test.ts",
            "import { shared } from './lib/shared';\nshared;\n",
        ),
    ]);
    commit_change(repo.path(), "lib/shared.ts", "export const shared = 2;\n");

    let output = run_labels(repo.path());

    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "//:all\n//pkg/a:all\n//pkg/b:all\n");
}

#[test]
fn bazel_labels_report_the_count_of_affected_test_files_without_a_package() {
    let repo = init_bazel_repo(&[
        ("tests/top.test.ts", SHARED_IMPORT_TOP),
        ("tools/tool_test.js", SHARED_IMPORT_TOP),
    ]);
    commit_change(repo.path(), "lib/shared.ts", "export const shared = 2;\n");

    let output = run_labels(repo.path());

    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "//pkg/a:all\n//pkg/b:all\n");
    assert_eq!(
        stderr_of(&output),
        "soll: 2 affected test file(s) have no Bazel package\n"
    );
}

#[test]
fn bazel_labels_print_nothing_on_stdout_when_only_orphan_test_files_are_affected() {
    let repo = init_bazel_repo(&[("tests/top.test.ts", SHARED_IMPORT_TOP)]);
    commit_change(repo.path(), "tests/top.test.ts", "export const top = 2;\n");

    let output = run_labels(repo.path());

    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "");
    assert_eq!(
        stderr_of(&output),
        "soll: 1 affected test file(s) have no Bazel package\n"
    );
}

#[test]
fn bazel_labels_print_the_workspace_label_when_a_deopt_widens_to_the_workspace() {
    let repo = init_bazel_repo(&[("tests/top.test.ts", SHARED_IMPORT_TOP)]);
    commit_change(repo.path(), "MODULE.bazel", "module(name = \"renamed\")\n");

    let output = run_labels(repo.path());

    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "//...\n");
    assert_eq!(stderr_of(&output), "");
}

#[test]
fn bazel_labels_print_nothing_and_exit_zero_when_no_test_file_is_affected() {
    let repo = init_bazel_repo(&[]);
    commit_change(repo.path(), "lib/unused.ts", "export const unused = 2;\n");

    let output = run_labels(repo.path());

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(stdout_of(&output), "");
    assert_eq!(stderr_of(&output), "");
}

#[test]
fn explicit_json_format_prints_the_json_envelope() {
    let repo = init_bazel_repo(&[]);
    commit_change(repo.path(), "lib/unused.ts", "export const unused = 2;\n");

    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--no-cache",
            "--base",
            "baseline",
            "--format",
            "json",
        ])
        .current_dir(repo.path())
        .output()
        .expect("spawn soll binary");

    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    assert_eq!(value["data"]["files"][0]["path"], "lib/unused.ts");
}
