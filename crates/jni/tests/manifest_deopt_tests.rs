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
