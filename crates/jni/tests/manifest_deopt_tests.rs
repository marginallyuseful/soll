//! Regression tests for F-1 on the **JNI** path (Kotlin/Gradle/JVM test
//! selection). Mirrors `crates/napi/tests/manifest_deopt_tests.rs`: the
//! manifest-deopt wiring must be consistent across every soll consumption
//! surface (CLI, napi, JNI), not just the CLI binary.

use std::fs;
use std::path::Path;
use std::process::Command;

use soll_core::vfs::OsFs;
use soll_jni::SollJni;
use tempfile::TempDir;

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

fn pnpm_lock(lodash_version: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\npackages:\n  lodash@{lodash_version}:\n    resolution: {{integrity: sha512-v{lodash_version}==}}\n"
    )
}

fn init_repo_with_lockfile() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();

    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);

    fs::write(
        root.join("a.ts"),
        "import lodash from 'lodash';\nexport const a = lodash;\n",
    )
    .unwrap();
    fs::write(root.join("pnpm-lock.yaml"), pnpm_lock("4.17.20")).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);

    dir
}

#[test]
fn jni_get_affected_files_selects_importer_of_bumped_lockfile_package() {
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    fs::write(root.join("pnpm-lock.yaml"), pnpm_lock("4.17.21")).unwrap();

    let root_str = root.to_string_lossy().to_string();
    let files = vec![root.join("a.ts").to_string_lossy().to_string()];
    let (scope, _result) = SollJni::build(&root_str, &files, &OsFs).expect("the graph builds");

    let result = scope.get_affected_files(
        &["pnpm-lock.yaml".to_string()],
        soll_graph::SelectionTask::default(),
    );
    let paths: Vec<&str> = result
        .affected_files
        .iter()
        .map(|f| f.path.as_str())
        .collect();

    assert!(
        paths.contains(&"a.ts"),
        "a.ts imports lodash, so it must be affected by the lockfile bump via the JNI path, got: {paths:?}"
    );
}

#[test]
fn jni_get_affected_files_detects_committed_bump_on_default_branch() {
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    // Bump the lockfile to 4.17.21 AND COMMIT it (clean working tree, still on main).
    // This makes merge-base(main) == HEAD, so without the ~1 fallback,
    // base content == disk content → no diff → empty affected set.
    fs::write(root.join("pnpm-lock.yaml"), pnpm_lock("4.17.21")).unwrap();
    git(root, &["add", "pnpm-lock.yaml"]);
    git(root, &["commit", "-m", "bump lodash to 4.17.21"]);

    let root_str = root.to_string_lossy().to_string();
    let files = vec![root.join("a.ts").to_string_lossy().to_string()];
    let (scope, _result) = SollJni::build(&root_str, &files, &OsFs).expect("the graph builds");

    let result = scope.get_affected_files(
        &["pnpm-lock.yaml".to_string()],
        soll_graph::SelectionTask::default(),
    );
    let paths: Vec<&str> = result
        .affected_files
        .iter()
        .map(|f| f.path.as_str())
        .collect();

    assert!(
        paths.contains(&"a.ts"),
        "a.ts imports lodash, so it must be affected by the committed lockfile bump \
         via the ~1 degenerate-base fallback, got: {paths:?}"
    );
}

fn init_bazel_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();

    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);

    for (relative, content) in [
        ("pkg/BUILD.bazel", "# targets\n"),
        ("pkg/a.ts", "export const a = 1;\n"),
        ("other/c.ts", "export const c = 1;\n"),
        ("MODULE.bazel", "module(name = \"repo\")\n"),
    ] {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);

    dir
}

fn affected_paths_of(root: &Path, changed: &str, task: soll_graph::SelectionTask) -> Vec<String> {
    let root_str = root.to_string_lossy().to_string();
    let files: Vec<String> = ["pkg/BUILD.bazel", "pkg/a.ts", "other/c.ts", "MODULE.bazel"]
        .iter()
        .map(|f| root.join(f).to_string_lossy().to_string())
        .collect();
    let (scope, _result) = SollJni::build(&root_str, &files, &OsFs).expect("the graph builds");
    let result = scope.get_affected_files(&[changed.to_string()], task);
    let mut paths: Vec<String> = result
        .affected_files
        .iter()
        .map(|f| f.path.clone())
        .collect();
    paths.sort();
    paths
}

#[test]
fn jni_typecheck_widens_a_changed_build_file_to_its_package() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/BUILD.bazel"), "# changed\n").unwrap();

    let paths = affected_paths_of(
        root,
        "pkg/BUILD.bazel",
        soll_graph::SelectionTask::Typecheck,
    );

    assert_eq!(paths, vec!["pkg/BUILD.bazel", "pkg/a.ts"]);
}

#[test]
fn jni_test_task_selects_no_unrelated_file_for_a_changed_build_file() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/BUILD.bazel"), "# changed\n").unwrap();

    let paths = affected_paths_of(root, "pkg/BUILD.bazel", soll_graph::SelectionTask::Test);

    assert_eq!(paths, vec!["pkg/BUILD.bazel"]);
}

#[test]
fn jni_test_task_selects_no_unrelated_file_for_a_changed_module_bazel() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("MODULE.bazel"), "module(name = \"renamed\")\n").unwrap();

    let paths = affected_paths_of(root, "MODULE.bazel", soll_graph::SelectionTask::Test);

    assert_eq!(paths, vec!["MODULE.bazel"]);
}

fn bazel_changes_json_of(
    root: &Path,
    changed: &str,
    task: soll_graph::SelectionTask,
) -> serde_json::Value {
    let root_str = root.to_string_lossy().to_string();
    let files: Vec<String> = ["pkg/BUILD.bazel", "pkg/a.ts", "other/c.ts", "MODULE.bazel"]
        .iter()
        .map(|f| root.join(f).to_string_lossy().to_string())
        .collect();
    let (scope, _result) = SollJni::build(&root_str, &files, &OsFs).expect("the graph builds");
    let result = scope.get_affected_files(&[changed.to_string()], task);
    serde_json::to_value(&result).unwrap()["bazelChanges"].clone()
}

#[test]
fn jni_bazel_changes_lists_a_changed_build_file_for_each_task() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/BUILD.bazel"), "# changed\n").unwrap();

    for task in [
        soll_graph::SelectionTask::Test,
        soll_graph::SelectionTask::Typecheck,
    ] {
        assert_eq!(
            bazel_changes_json_of(root, "pkg/BUILD.bazel", task),
            serde_json::json!([{ "path": "pkg/BUILD.bazel", "kind": "build", "package": "pkg" }]),
            "task {task:?}"
        );
    }
}

#[test]
fn jni_bazel_changes_is_an_empty_list_without_a_bazel_file() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/a.ts"), "export const a = 2;\n").unwrap();

    for task in [
        soll_graph::SelectionTask::Test,
        soll_graph::SelectionTask::Typecheck,
    ] {
        assert_eq!(
            bazel_changes_json_of(root, "pkg/a.ts", task),
            serde_json::json!([]),
            "task {task:?}"
        );
    }
}

fn affected_tests_bazel_changes_json_of(
    root: &Path,
    changed: &str,
    for_task: bool,
) -> serde_json::Value {
    let root_str = root.to_string_lossy().to_string();
    let files: Vec<String> = ["pkg/BUILD.bazel", "pkg/a.ts", "other/c.ts", "MODULE.bazel"]
        .iter()
        .map(|f| root.join(f).to_string_lossy().to_string())
        .collect();
    let (scope, _result) = SollJni::build(&root_str, &files, &OsFs).expect("the graph builds");
    let changed = [changed.to_string()];
    let tests = ["pkg/a.ts".to_string()];
    let result = if for_task {
        scope
            .get_affected_tests_for_task(&changed, &tests, "test")
            .unwrap()
    } else {
        scope.get_affected_tests(&changed, &tests)
    };
    serde_json::to_value(&result).unwrap()["bazelChanges"].clone()
}

#[test]
fn jni_affected_tests_lists_a_changed_build_file_in_bazel_changes() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/BUILD.bazel"), "# changed\n").unwrap();

    for for_task in [false, true] {
        assert_eq!(
            affected_tests_bazel_changes_json_of(root, "pkg/BUILD.bazel", for_task),
            serde_json::json!([{ "path": "pkg/BUILD.bazel", "kind": "build", "package": "pkg" }]),
            "for_task {for_task}"
        );
    }
}

#[test]
fn jni_affected_tests_bazel_changes_is_an_empty_list_without_a_bazel_file() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/a.ts"), "export const a = 2;\n").unwrap();

    for for_task in [false, true] {
        assert_eq!(
            affected_tests_bazel_changes_json_of(root, "pkg/a.ts", for_task),
            serde_json::json!([]),
            "for_task {for_task}"
        );
    }
}

// Round 32, class 1: a file that a Cargo config includes is a build config. The JNI path keeps
// the wide selection of the CLI for it.
#[test]
fn jni_a_changed_file_that_a_cargo_config_includes_selects_the_graph() {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    fs::create_dir(root.join(".cargo")).unwrap();
    fs::create_dir(root.join("conf")).unwrap();
    fs::write(
        root.join(".cargo/config.toml"),
        "include = \"../conf/extra.toml\"\n",
    )
    .unwrap();
    fs::write(root.join("conf/extra.toml"), "[build]\njobs = 1\n").unwrap();
    fs::write(root.join("a.rs"), "pub fn a() {}\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    fs::write(root.join("conf/extra.toml"), "[build]\njobs = 2\n").unwrap();

    let root_str = root.to_string_lossy().to_string();
    let files = vec![root.join("a.rs").to_string_lossy().to_string()];
    let (scope, _result) = SollJni::build(&root_str, &files, &OsFs).expect("the graph builds");
    let result = scope.get_affected_files(
        &["conf/extra.toml".to_string()],
        soll_graph::SelectionTask::default(),
    );
    let paths: Vec<&str> = result
        .affected_files
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert!(paths.contains(&"a.rs"), "got: {paths:?}");
}
