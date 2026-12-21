//! Regression tests for F-1 on the **napi** path — the actual production
//! path used by `@soll/jest`, `@soll/vitest`, `@soll/bun`, and
//! `@soll/playwright`, all of which call `Soll.getAffectedFiles()` directly
//! (see `packages/*/src/index.ts`), never the `soll` CLI binary.
//!
//! `crates/cli`'s F-1 fix alone does not cover this path: `get_affected_files`
//! previously only ran `AffectedSet::compute` over an interner lookup of the
//! literal changed paths, with no manifest classification, lockfile diffing,
//! or deopt handling at all. See docs/briefs/f1-lockfile-deopt.md.

use std::fs;
use std::path::Path;
use std::process::Command;

use soll_core::vfs::OsFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};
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

/// Initializes a git repo with one committed source file importing `lodash`
/// and a committed `pnpm-lock.yaml` pinning `lodash@4.17.20`.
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

fn build(root: &Path) -> SollInner {
    let input = BuildGraphInput {
        root: root.to_string_lossy().to_string(),
        // Matches real usage: `include` is source-file globs only, never the
        // lockfile itself. Files are root-prefixed absolute-style paths,
        // matching `BuildGraphInput`'s convention elsewhere in this crate.
        files: vec![root.join("a.ts").to_string_lossy().to_string()],
        base_ref: None,
        config: None,
    };
    let (inner, _result) = SollInner::build(input, &OsFs).expect("the graph builds");
    inner
}

#[test]
fn napi_get_affected_files_selects_importer_of_bumped_lockfile_package() {
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    // Bump lodash in the working tree, uncommitted — mirrors what
    // `getChangedFiles()` would report as a changed file in production.
    fs::write(root.join("pnpm-lock.yaml"), pnpm_lock("4.17.21")).unwrap();

    let scope = build(root);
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
        "a.ts imports lodash, so it must be affected by the lockfile bump via the napi path, got: {paths:?}"
    );
}

#[test]
fn napi_get_affected_files_deopts_to_workspace_for_new_lockfile() {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();

    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);

    fs::write(root.join("a.ts"), "export const a = 1;\n").unwrap();
    fs::write(root.join("b.ts"), "export const b = 1;\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);

    // A brand-new, never-committed lockfile: no base pre-image exists.
    fs::write(root.join("pnpm-lock.yaml"), pnpm_lock("4.17.21")).unwrap();

    let input = BuildGraphInput {
        root: root.to_string_lossy().to_string(),
        files: vec![
            root.join("a.ts").to_string_lossy().to_string(),
            root.join("b.ts").to_string_lossy().to_string(),
        ],
        base_ref: None,
        config: None,
    };
    let (scope, _result) = SollInner::build(input, &OsFs).expect("the graph builds");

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
        !paths.is_empty(),
        "a lockfile change with no base pre-image must never prune to an empty affected set"
    );
    assert!(paths.contains(&"a.ts"));
    assert!(paths.contains(&"b.ts"));
}

#[test]
fn napi_get_affected_files_honours_manifest_deopt_config_toggle() {
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    fs::write(root.join("pnpm-lock.yaml"), pnpm_lock("4.17.21")).unwrap();

    let mut config = soll_core::config::SollConfig::default();
    config.affected.manifest_deopt = false;

    let input = BuildGraphInput {
        root: root.to_string_lossy().to_string(),
        files: vec![root.join("a.ts").to_string_lossy().to_string()],
        base_ref: None,
        config: Some(config),
    };
    let (scope, _result) = SollInner::build(input, &OsFs).expect("the graph builds");

    let result = scope.get_affected_files(
        &["pnpm-lock.yaml".to_string()],
        soll_graph::SelectionTask::default(),
    );
    assert!(
        result.affected_files.is_empty(),
        "manifest-deopt = false must disable auto-detection on the napi path too, got: {:?}",
        result.affected_files
    );
}

#[test]
fn napi_get_affected_files_detects_committed_bump_on_default_branch() {
    let dir = init_repo_with_lockfile();
    let root = dir.path();

    // Bump the lockfile to 4.17.21 AND COMMIT it (clean working tree, still on main).
    // This makes merge-base(main) == HEAD, so without the ~1 fallback,
    // base content == disk content → no diff → empty affected set.
    fs::write(root.join("pnpm-lock.yaml"), pnpm_lock("4.17.21")).unwrap();
    git(root, &["add", "pnpm-lock.yaml"]);
    git(root, &["commit", "-m", "bump lodash to 4.17.21"]);

    let scope = build(root);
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

fn affected_paths_of(scope: &SollInner, changed: &str) -> Vec<String> {
    let result =
        scope.get_affected_files(&[changed.to_string()], soll_graph::SelectionTask::default());
    let mut paths: Vec<String> = result
        .affected_files
        .iter()
        .map(|f| f.path.clone())
        .collect();
    paths.sort();
    paths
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
        ("pkg/nested/BUILD", "# nested\n"),
        ("pkg/nested/b.ts", "export const b = 1;\n"),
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

fn build_bazel_scope(root: &Path) -> SollInner {
    let files = [
        "pkg/BUILD.bazel",
        "pkg/a.ts",
        "pkg/nested/BUILD",
        "pkg/nested/b.ts",
        "other/c.ts",
        "MODULE.bazel",
    ];
    let input = BuildGraphInput {
        root: root.to_string_lossy().to_string(),
        files: files
            .iter()
            .map(|f| root.join(f).to_string_lossy().to_string())
            .collect(),
        base_ref: None,
        config: None,
    };
    SollInner::build(input, &OsFs).expect("the graph builds").0
}

#[test]
fn napi_get_affected_files_widens_a_changed_build_file_to_its_package() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/BUILD.bazel"), "# changed\n").unwrap();

    let paths = affected_paths_of(&build_bazel_scope(root), "pkg/BUILD.bazel");

    assert_eq!(paths, vec!["pkg/BUILD.bazel", "pkg/a.ts"]);
}

#[test]
fn napi_get_affected_files_deopts_to_workspace_for_module_bazel() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("MODULE.bazel"), "module(name = \"renamed\")\n").unwrap();

    let paths = affected_paths_of(&build_bazel_scope(root), "MODULE.bazel");

    assert_eq!(paths.len(), 6, "{paths:?}");
}

fn affected_paths_for_task(
    scope: &SollInner,
    changed: &str,
    task: soll_graph::SelectionTask,
) -> Vec<String> {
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
fn napi_test_task_selects_no_unrelated_file_for_a_changed_build_file() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/BUILD.bazel"), "# changed\n").unwrap();

    let paths = affected_paths_for_task(
        &build_bazel_scope(root),
        "pkg/BUILD.bazel",
        soll_graph::SelectionTask::Test,
    );

    assert_eq!(paths, vec!["pkg/BUILD.bazel"]);
}

#[test]
fn napi_test_task_selects_no_unrelated_file_for_a_changed_module_bazel() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("MODULE.bazel"), "module(name = \"renamed\")\n").unwrap();

    let paths = affected_paths_for_task(
        &build_bazel_scope(root),
        "MODULE.bazel",
        soll_graph::SelectionTask::Test,
    );

    assert_eq!(paths, vec!["MODULE.bazel"]);
}

fn bazel_change_entries(
    scope: &SollInner,
    changed: &str,
    task: soll_graph::SelectionTask,
) -> Vec<(String, String, String)> {
    scope
        .get_affected_files(&[changed.to_string()], task)
        .bazel_changes
        .into_iter()
        .map(|c| (c.path, c.kind, c.package))
        .collect()
}

#[test]
fn napi_bazel_changes_lists_a_changed_build_file_for_each_task() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/BUILD.bazel"), "# changed\n").unwrap();
    let scope = build_bazel_scope(root);

    for task in [
        soll_graph::SelectionTask::Test,
        soll_graph::SelectionTask::Typecheck,
    ] {
        assert_eq!(
            bazel_change_entries(&scope, "pkg/BUILD.bazel", task),
            vec![(
                "pkg/BUILD.bazel".to_string(),
                "build".to_string(),
                "pkg".to_string()
            )],
            "task {task:?}"
        );
    }
}

#[test]
fn napi_bazel_changes_is_an_empty_list_without_a_bazel_file() {
    let dir = init_bazel_repo();
    let root = dir.path();
    fs::write(root.join("pkg/a.ts"), "export const a = 2;\n").unwrap();
    let scope = build_bazel_scope(root);

    for task in [
        soll_graph::SelectionTask::Test,
        soll_graph::SelectionTask::Typecheck,
    ] {
        assert!(
            bazel_change_entries(&scope, "pkg/a.ts", task).is_empty(),
            "task {task:?}"
        );
    }
}
