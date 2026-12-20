use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn bazel_repo() -> TempDir {
    bazel_repo_with(&[])
}

fn bazel_repo_with(extra: &[(&str, &str)]) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    for (path, content) in [
        ("pkg/BUILD.bazel", "# targets\n"),
        ("pkg/src/a.ts", "export const a = 1;\n"),
        ("pkg/src/a.test.ts", "import { a } from './a';\na;\n"),
        ("pkg/rules/macros.bzl", "def macro():\n    pass\n"),
        ("other/BUILD", "# targets\n"),
        ("other/src/b.ts", "export const b = 1;\n"),
        ("other/src/b.test.ts", "import { b } from './b';\nb;\n"),
        ("tools/macros.bzl", "def macro():\n    pass\n"),
        ("macros.bzl", "def macro():\n    pass\n"),
        ("MODULE.bazel.lock", "{}\n"),
        (".bazelrc", "build --jobs=2\n"),
    ]
    .into_iter()
    .chain(extra.iter().copied())
    {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn affected(root: &Path, task: Option<&str>, changed: &[&str]) -> Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--no-cache"]);
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    let output = command
        .arg("--changed")
        .args(changed)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    assert!(
        output.status.success(),
        "soll affected failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("stdout is JSON")
}

fn inspect_edge(root: &Path, file: &str, specifier: &str) -> (String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", file])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let envelope: Value = serde_json::from_slice(&output.stdout).expect("stdout is JSON");
    let edges: Vec<&Value> = envelope["data"]["edges"]
        .as_array()
        .expect("edges array")
        .iter()
        .filter(|edge| edge["rawSpecifier"] == specifier)
        .collect();
    assert_eq!(edges.len(), 1, "one edge for {specifier}: {envelope}");
    (
        edges[0]["to"].as_str().expect("edge target").to_string(),
        edges[0]["kind"].as_str().expect("edge kind").to_string(),
    )
}

fn shown(envelope: &Value) -> Value {
    json!({
        "files": selected(envelope),
        "deopts": envelope["data"]["deopts"],
        "bazelChanges": envelope["data"]["bazelChanges"],
    })
}

fn selected(envelope: &Value) -> BTreeSet<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("files array")
        .iter()
        .map(|f| f["path"].as_str().expect("path").to_string())
        .collect()
}

fn selected_tests(envelope: &Value) -> BTreeSet<String> {
    selected(envelope)
        .into_iter()
        .filter(|path| path.ends_with(".test.ts"))
        .collect()
}

fn deopt_paths(envelope: &Value) -> Vec<String> {
    envelope["data"]["deopts"]
        .as_array()
        .expect("deopts array")
        .iter()
        .map(|d| d["path"].as_str().expect("path").to_string())
        .collect()
}

#[test]
fn bazel_changes_test_task_build_file_selects_no_test() {
    let repo = bazel_repo();
    let envelope = affected(repo.path(), Some("test"), &["pkg/BUILD.bazel"]);
    assert_eq!(
        selected_tests(&envelope),
        BTreeSet::new(),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        deopt_paths(&envelope),
        Vec::<String>::new(),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        envelope["data"]["bazelChanges"],
        json!([{ "path": "pkg/BUILD.bazel", "kind": "build", "package": "pkg" }]),
        "{}",
        shown(&envelope)
    );
}

#[test]
fn bazel_changes_test_task_plain_build_file_is_a_build_change() {
    let repo = bazel_repo();
    let envelope = affected(repo.path(), Some("test"), &["other/BUILD"]);
    assert_eq!(
        selected_tests(&envelope),
        BTreeSet::new(),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        envelope["data"]["bazelChanges"],
        json!([{ "path": "other/BUILD", "kind": "build", "package": "other" }]),
        "{}",
        shown(&envelope)
    );
}

#[test]
fn bazel_changes_test_task_lock_file_selects_no_test() {
    let repo = bazel_repo();
    let envelope = affected(repo.path(), Some("test"), &["MODULE.bazel.lock"]);
    assert_eq!(
        selected_tests(&envelope),
        BTreeSet::new(),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        deopt_paths(&envelope),
        Vec::<String>::new(),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        envelope["data"]["bazelChanges"],
        json!([{ "path": "MODULE.bazel.lock", "kind": "workspace", "package": "" }]),
        "{}",
        shown(&envelope)
    );
}

#[test]
fn bazel_changes_test_task_macro_without_a_build_file_has_the_root_package() {
    let repo = bazel_repo();
    let envelope = affected(repo.path(), Some("test"), &["tools/macros.bzl"]);
    assert_eq!(
        selected_tests(&envelope),
        BTreeSet::new(),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        deopt_paths(&envelope),
        Vec::<String>::new(),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        envelope["data"]["bazelChanges"],
        json!([{ "path": "tools/macros.bzl", "kind": "macro", "package": "" }]),
        "{}",
        shown(&envelope)
    );
}

#[test]
fn bazel_changes_test_task_macro_below_a_build_file_has_that_package() {
    let repo = bazel_repo();
    let envelope = affected(repo.path(), Some("test"), &["pkg/rules/macros.bzl"]);
    assert_eq!(
        selected_tests(&envelope),
        BTreeSet::new(),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        envelope["data"]["bazelChanges"],
        json!([{ "path": "pkg/rules/macros.bzl", "kind": "macro", "package": "pkg" }]),
        "{}",
        shown(&envelope)
    );
}

#[test]
fn bazel_changes_test_task_bazel_files_next_to_a_source_select_what_the_source_selects() {
    let repo = bazel_repo();
    let source_only = affected(repo.path(), Some("test"), &["pkg/src/a.ts"]);
    let with_bazel = affected(
        repo.path(),
        Some("test"),
        &[
            "pkg/BUILD.bazel",
            "pkg/src/a.ts",
            "MODULE.bazel.lock",
            "tools/macros.bzl",
        ],
    );
    assert!(
        selected_tests(&source_only).contains("pkg/src/a.test.ts"),
        "{}",
        shown(&source_only)
    );
    assert_eq!(
        selected_tests(&with_bazel),
        selected_tests(&source_only),
        "{}",
        shown(&with_bazel)
    );
    assert_eq!(
        deopt_paths(&with_bazel),
        Vec::<String>::new(),
        "{}",
        shown(&with_bazel)
    );
}

#[test]
fn bazel_changes_test_task_lists_each_file_once_sorted_by_path() {
    let repo = bazel_repo();
    let envelope = affected(
        repo.path(),
        Some("test"),
        &[
            "tools/macros.bzl",
            "pkg/BUILD.bazel",
            "pkg/BUILD.bazel",
            "pkg/src/a.ts",
            "macros.bzl",
            "MODULE.bazel.lock",
            ".bazelrc",
        ],
    );
    assert_eq!(
        envelope["data"]["bazelChanges"],
        json!([
            { "path": ".bazelrc", "kind": "workspace", "package": "" },
            { "path": "MODULE.bazel.lock", "kind": "workspace", "package": "" },
            { "path": "macros.bzl", "kind": "macro", "package": "" },
            { "path": "pkg/BUILD.bazel", "kind": "build", "package": "pkg" },
            { "path": "tools/macros.bzl", "kind": "macro", "package": "" },
        ]),
        "{}",
        shown(&envelope)
    );
}

#[test]
fn bazel_changes_typecheck_task_keeps_the_package_deopt() {
    let repo = bazel_repo();
    for task in [Some("typecheck"), None] {
        let envelope = affected(repo.path(), task, &["pkg/BUILD.bazel"]);
        let expected: BTreeSet<String> = [
            "pkg/BUILD.bazel",
            "pkg/rules/macros.bzl",
            "pkg/src/a.test.ts",
            "pkg/src/a.ts",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(
            selected(&envelope),
            expected,
            "task {task:?}: {}",
            shown(&envelope)
        );
        assert_eq!(
            deopt_paths(&envelope),
            vec!["pkg/BUILD.bazel"],
            "task {task:?}: {}",
            shown(&envelope)
        );
        assert_eq!(
            envelope["data"]["deopts"][0]["scope"],
            "bazel-package:pkg",
            "task {task:?}: {}",
            shown(&envelope)
        );
    }
}

#[test]
fn bazel_changes_typecheck_task_keeps_the_workspace_deopt() {
    let repo = bazel_repo();
    for (task, changed) in [
        (Some("typecheck"), "MODULE.bazel.lock"),
        (None, "MODULE.bazel.lock"),
        (Some("typecheck"), "tools/macros.bzl"),
        (None, "tools/macros.bzl"),
    ] {
        let envelope = affected(repo.path(), task, &[changed]);
        let tests = selected_tests(&envelope);
        assert!(
            tests.contains("pkg/src/a.test.ts"),
            "{changed}: {}",
            shown(&envelope)
        );
        assert!(
            tests.contains("other/src/b.test.ts"),
            "{changed}: {}",
            shown(&envelope)
        );
        assert_eq!(
            envelope["data"]["deopts"][0]["scope"],
            "workspace",
            "{changed}: {}",
            shown(&envelope)
        );
    }
}

#[test]
fn bazel_changes_typecheck_task_fills_the_list() {
    let repo = bazel_repo();
    for task in [Some("typecheck"), None] {
        let envelope = affected(
            repo.path(),
            task,
            &[
                "pkg/BUILD.bazel",
                "MODULE.bazel.lock",
                "pkg/rules/macros.bzl",
            ],
        );
        assert_eq!(
            envelope["data"]["bazelChanges"],
            json!([
                { "path": "MODULE.bazel.lock", "kind": "workspace", "package": "" },
                { "path": "pkg/BUILD.bazel", "kind": "build", "package": "pkg" },
                { "path": "pkg/rules/macros.bzl", "kind": "macro", "package": "pkg" },
            ]),
            "task {task:?}: {}",
            shown(&envelope)
        );
    }
}

#[test]
fn bazel_changes_is_an_empty_list_without_a_bazel_file() {
    let repo = bazel_repo();
    for task in [Some("test"), Some("typecheck"), None] {
        let envelope = affected(repo.path(), task, &["pkg/src/a.ts"]);
        assert_eq!(
            envelope["data"]["bazelChanges"],
            json!([]),
            "task {task:?}: {}",
            shown(&envelope)
        );
    }
}

const BUILD_READER: (&str, &str) = (
    "pkg/src/build.test.ts",
    "import build from '../BUILD.bazel?raw';\nbuild;\n",
);

#[test]
fn bazel_changes_test_task_build_file_selects_the_test_with_an_edge_to_it() {
    let repo = bazel_repo_with(&[BUILD_READER]);
    assert_eq!(
        inspect_edge(repo.path(), "pkg/src/build.test.ts", "../BUILD.bazel?raw"),
        ("pkg/BUILD.bazel".to_string(), "Resolved".to_string())
    );
    let control = affected(repo.path(), Some("test"), &["pkg/src/a.ts"]);
    assert_eq!(
        selected_tests(&control),
        BTreeSet::from(["pkg/src/a.test.ts".to_string()]),
        "{}",
        shown(&control)
    );

    let envelope = affected(repo.path(), Some("test"), &["pkg/BUILD.bazel"]);
    assert_eq!(
        selected_tests(&envelope),
        BTreeSet::from(["pkg/src/build.test.ts".to_string()]),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        deopt_paths(&envelope),
        Vec::<String>::new(),
        "{}",
        shown(&envelope)
    );
    assert_eq!(
        envelope["data"]["bazelChanges"],
        json!([{ "path": "pkg/BUILD.bazel", "kind": "build", "package": "pkg" }]),
        "{}",
        shown(&envelope)
    );
}

fn bazel_labels(root: &Path, task: &str, changed: &[&str]) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--no-cache",
            "--task",
            task,
            "--format",
            "bazel-labels",
        ])
        .arg("--changed")
        .args(changed)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    assert!(
        output.status.success(),
        "soll affected failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn bazel_changes_test_task_bazel_labels_agree_with_bazel_changes() {
    let repo = bazel_repo();
    for (changed, kind, package, labels) in [
        ("pkg/BUILD.bazel", "build", "pkg", ["//pkg:all"]),
        ("MODULE.bazel.lock", "workspace", "", ["//..."]),
        (".bazelrc", "workspace", "", ["//..."]),
    ] {
        let envelope = affected(repo.path(), Some("test"), &[changed]);
        assert_eq!(
            envelope["data"]["bazelChanges"],
            json!([{ "path": changed, "kind": kind, "package": package }]),
            "{}",
            shown(&envelope)
        );
        assert_eq!(
            bazel_labels(repo.path(), "test", &[changed]),
            labels
                .into_iter()
                .map(str::to_string)
                .collect::<BTreeSet<_>>(),
            "{changed}: {}",
            shown(&envelope)
        );
    }
}
