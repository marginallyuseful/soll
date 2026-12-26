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
    run_labels_with(root, &[])
}

fn run_labels_with(root: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--no-cache",
            "--base",
            "baseline",
            "--format",
            "bazel-labels",
        ])
        .args(extra)
        .current_dir(root)
        .output()
        .expect("spawn soll binary")
}

fn run_soll(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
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
    assert_eq!(
        stderr_of(&output),
        "soll: 1 affected file(s) have no Bazel package\n"
    );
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
fn bazel_labels_report_the_count_of_affected_files_without_a_package() {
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
        "soll: 3 affected file(s) have no Bazel package\n"
    );
}

#[test]
fn bazel_labels_print_nothing_on_stdout_when_only_files_without_a_package_are_affected() {
    let repo = init_bazel_repo(&[("tests/top.test.ts", SHARED_IMPORT_TOP)]);
    commit_change(repo.path(), "tests/top.test.ts", "export const top = 2;\n");

    let output = run_labels(repo.path());

    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "");
    assert_eq!(
        stderr_of(&output),
        "soll: 1 affected file(s) have no Bazel package\n"
    );
}

#[test]
fn bazel_labels_name_the_package_of_an_affected_file_that_is_not_a_test_file() {
    let repo = init_bazel_repo(&[]);
    commit_change(repo.path(), "pkg/c/helper.ts", "export const helper = 1;\n");

    let output = run_labels(repo.path());

    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "//pkg/c:all\n");
    assert_eq!(stderr_of(&output), "");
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
fn bazel_labels_print_nothing_and_exit_zero_when_no_file_is_affected() {
    let repo = init_bazel_repo(&[]);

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

const GHOST_FILE_ERROR: &str = "soll: changed file not in graph: ghost.ts: baseline has no content for it and no file imports it; pass --base with a revision that has the file\n";

#[test]
fn bazel_labels_print_an_unknown_changed_path_on_stderr_and_exit_one_without_strict() {
    let repo = init_bazel_repo(&[]);

    let output = run_labels_with(repo.path(), &["--changed", "ghost.ts"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout_of(&output), "");
    assert_eq!(stderr_of(&output), GHOST_FILE_ERROR);
}

#[test]
fn bazel_labels_with_strict_print_soft_errors_on_stderr_and_exit_one() {
    let repo = init_bazel_repo(&[]);

    let output = run_labels_with(repo.path(), &["--strict", "--changed", "ghost.ts"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout_of(&output), "");
    assert_eq!(stderr_of(&output), GHOST_FILE_ERROR);
}

#[test]
fn bazel_labels_print_one_stderr_line_and_no_envelope_on_a_hard_failure() {
    let repo = init_bazel_repo(&[]);

    let output = run_soll(
        repo.path(),
        &[
            "affected",
            "--no-cache",
            "--base",
            "no-such-ref",
            "--format",
            "bazel-labels",
        ],
    );

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout_of(&output), "");
    let stderr = stderr_of(&output);
    assert_eq!(stderr.lines().count(), 1, "stderr: {stderr}");
    assert!(stderr.starts_with("soll: "), "stderr: {stderr}");
}

#[test]
fn bazel_labels_format_conflicts_with_explain() {
    let repo = init_bazel_repo(&[]);

    let output = run_soll(
        repo.path(),
        &["affected", "--format", "bazel-labels", "--explain"],
    );

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout_of(&output), "");
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains("the argument '--format <FORMAT>' cannot be used with '--explain'"),
        "stderr: {stderr}"
    );
}

#[test]
fn bazel_labels_format_conflicts_with_a_plugin_name() {
    let repo = init_bazel_repo(&[]);

    let output = run_soll(
        repo.path(),
        &["affected", "gha", "--format", "bazel-labels"],
    );

    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout_of(&output), "");
    let stderr = stderr_of(&output);
    assert!(
        stderr.contains("the argument '[PLUGIN]' cannot be used with '--format <FORMAT>'"),
        "stderr: {stderr}"
    );
}

const DEOPT_ON: &str = "";
const DEOPT_OFF: &str = "[affected]\nmanifest-deopt = false\n";
const BOTH_CONFIGS: [&str; 2] = [DEOPT_ON, DEOPT_OFF];

fn init_kinds_repo(config: &str) -> TempDir {
    init_bazel_repo(&[
        ("soll.toml", config),
        ("a/BUILD.bazel", "# targets\n"),
        ("a/a.ts", "export const a = 1;\n"),
        ("a/a.test.ts", "import { a } from './a';\na;\n"),
        ("tools/defs.bzl", "def macro():\n    pass\n"),
        ("WORKSPACE", "workspace(name = \"repo\")\n"),
    ])
}

fn commit_changes(root: &Path, changes: &[(&str, &str)]) {
    for (relative, content) in changes {
        write_file(root, relative, content);
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "change"]);
}

fn labels_of_changes(config: &str, task: &str, changes: &[(&str, &str)]) -> String {
    let repo = init_kinds_repo(config);
    commit_changes(repo.path(), changes);
    let output = run_labels_with(repo.path(), &["--task", task]);
    assert!(output.status.success(), "stderr: {}", stderr_of(&output));
    stdout_of(&output)
}

#[test]
fn bazel_labels_name_the_package_of_a_changed_build_file() {
    for config in BOTH_CONFIGS {
        for task in ["test", "typecheck"] {
            let labels = labels_of_changes(config, task, &[("a/BUILD.bazel", "# changed\n")]);
            assert_eq!(labels, "//a:all\n", "{task} {config:?}");
        }
    }
}

#[test]
fn bazel_labels_name_the_root_package_for_a_changed_root_build_file() {
    for config in BOTH_CONFIGS {
        let repo = init_kinds_repo(config);
        commit_change(repo.path(), "BUILD", "# targets\n");

        let output = run_labels_with(repo.path(), &["--task", "test"]);

        assert!(output.status.success(), "stderr: {}", stderr_of(&output));
        assert_eq!(stdout_of(&output), "//:all\n", "{config:?}");
    }
}

#[test]
fn bazel_labels_print_the_workspace_label_for_a_changed_bzl_file() {
    for config in BOTH_CONFIGS {
        for task in ["test", "typecheck"] {
            let labels = labels_of_changes(
                config,
                task,
                &[("tools/defs.bzl", "def macro():\n    return 1\n")],
            );
            assert_eq!(labels, "//...\n", "{task} {config:?}");
        }
    }
}

#[test]
fn bazel_labels_print_the_workspace_label_for_a_changed_workspace_file() {
    for config in BOTH_CONFIGS {
        for (file, content) in [
            ("WORKSPACE", "workspace(name = \"renamed\")\n"),
            ("MODULE.bazel", "module(name = \"renamed\")\n"),
            (".bazelrc", "build --jobs=2\n"),
        ] {
            let labels = labels_of_changes(config, "test", &[(file, content)]);
            assert_eq!(labels, "//...\n", "{file} {config:?}");
        }
    }
}

#[test]
fn bazel_labels_add_the_package_of_a_changed_build_file_to_the_labels_of_the_affected_files() {
    for config in BOTH_CONFIGS {
        let labels = labels_of_changes(
            config,
            "test",
            &[
                ("a/BUILD.bazel", "# changed\n"),
                ("pkg/c/helper.ts", "export const helper = 1;\n"),
            ],
        );
        assert_eq!(labels, "//a:all\n//pkg/c:all\n", "{config:?}");
    }
}

#[test]
fn bazel_labels_print_only_the_workspace_label_when_a_macro_and_a_source_change() {
    for config in BOTH_CONFIGS {
        let labels = labels_of_changes(
            config,
            "test",
            &[
                ("tools/defs.bzl", "def macro():\n    return 1\n"),
                ("pkg/c/helper.ts", "export const helper = 1;\n"),
            ],
        );
        assert_eq!(labels, "//...\n", "{config:?}");
    }
}

#[test]
fn bazel_labels_map_the_files_of_a_deleted_build_file_to_the_nearest_remaining_package() {
    for config in BOTH_CONFIGS {
        let repo = init_bazel_repo(&[
            ("soll.toml", config),
            ("a/BUILD.bazel", "# targets\n"),
            ("a/sub/BUILD.bazel", "# targets\n"),
            ("a/sub/x.ts", "export const x = 1;\n"),
            ("a/sub/x.test.ts", "import { x } from './x';\nx;\n"),
        ]);
        git(repo.path(), &["rm", "-q", "a/sub/BUILD.bazel"]);
        commit_changes(repo.path(), &[("a/sub/x.ts", "export const x = 2;\n")]);

        let output = run_labels_with(repo.path(), &["--task", "test"]);

        assert!(output.status.success(), "stderr: {}", stderr_of(&output));
        assert_eq!(stdout_of(&output), "//a:all\n", "{config:?}");
    }
}
