#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("directory");
    std::fs::write(path, content).expect("file");
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn workspace() -> TempDir {
    let workspace = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = workspace.path();
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\nresolver = \"2\"\n",
    );
    for name in ["alpha", "beta"] {
        write(
            &root.join(format!("crates/{name}/Cargo.toml")),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        );
        write(
            &root.join(format!("crates/{name}/src/lib.rs")),
            "pub fn value() -> u32 {\n    1\n}\n",
        );
        write(
            &root.join(format!("crates/{name}/tests/it.rs")),
            &format!("use {name}::value;\n\n#[test]\nfn it_works() {{\n    assert_eq!(value(), 1);\n}}\n"),
        );
    }
    git(root, &["init", "-q"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "base"]);
    workspace
}

fn run_without_base(workspace: &Path, ci: bool) -> Output {
    run_with_args(workspace, &[], ci)
}

fn run_with_args(workspace: &Path, args: &[&str], ci: bool) -> Output {
    let bin = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let fake_cargo = bin.path().join("cargo");
    write(&fake_cargo, "#!/bin/sh\necho \"fake-cargo $*\"\n");
    std::fs::set_permissions(&fake_cargo, std::fs::Permissions::from_mode(0o755))
        .expect("executable");
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"));
    command.args(args).env("PATH", path).current_dir(workspace);
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    if ci {
        command.env("CI", "true");
    }
    command.output().expect("spawn cargo-nextest-soll")
}

#[test]
fn a_modified_file_without_base_runs_the_tests_of_its_crate() {
    let workspace = workspace();
    write(
        &workspace.path().join("crates/alpha/src/lib.rs"),
        "pub fn value() -> u32 {\n    2\n}\n",
    );

    let output = run_without_base(workspace.path(), false);

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.contains("nextest-soll: 1 affected, 1 skipped (of 2 test targets)"),
        "{stderr}"
    );
    assert!(stdout.contains("package(alpha)"), "{stdout}");
    assert!(!stdout.contains("package(beta)"), "{stdout}");
}

#[test]
fn a_modified_file_without_base_in_ci_runs_no_test() {
    let workspace = workspace();
    write(
        &workspace.path().join("crates/alpha/src/lib.rs"),
        "pub fn value() -> u32 {\n    2\n}\n",
    );

    let output = run_without_base(workspace.path(), true);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(
        stderr.contains("nextest-soll: 0 affected, 2 skipped (of 2 test targets)"),
        "{stderr}"
    );
}

fn workspace_using_a_vendored_module() -> TempDir {
    let workspace = workspace();
    let root = workspace.path();
    write(
        &root.join("crates/alpha/src/lib.rs"),
        "#[path = \"../../../vendor/util.rs\"]\npub mod util;\n\npub fn value() -> u32 {\n    1\n}\n",
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "vendored module"]);
    workspace
}

fn vendor_donor(path: &Path) {
    write(&path.join("util.rs"), "pub fn helper() {}\n");
    git(path, &["init", "-q"]);
    git(path, &["add", "-A"]);
    git(path, &["commit", "-qm", "donor"]);
}

fn assert_clean_tree_runs_no_test(workspace: &Path) {
    for args in [&[][..], &["--base", "HEAD"][..]] {
        let output = run_with_args(workspace, args, false);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{stderr}");
        assert!(
            stderr.contains("nextest-soll: 0 affected, 2 skipped (of 2 test targets)"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn a_clean_tree_with_a_nested_repository_runs_no_test() {
    let workspace = workspace_using_a_vendored_module();
    std::fs::create_dir_all(workspace.path().join("vendor")).expect("directory");
    vendor_donor(&workspace.path().join("vendor"));
    assert_clean_tree_runs_no_test(workspace.path());
}

#[test]
fn a_clean_tree_with_a_submodule_runs_no_test() {
    let donor = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    vendor_donor(donor.path());
    let workspace = workspace_using_a_vendored_module();
    let url = donor.path().to_str().expect("a path");
    git(
        workspace.path(),
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "-q",
            "add",
            url,
            "vendor",
        ],
    );
    git(workspace.path(), &["commit", "-qm", "submodule"]);
    assert_clean_tree_runs_no_test(workspace.path());
}

#[test]
fn a_clean_tree_with_a_nested_worktree_runs_no_test() {
    let workspace = workspace_using_a_vendored_module();
    git(
        workspace.path(),
        &["worktree", "add", "-q", "--detach", "vendor", "HEAD"],
    );
    write(
        &workspace.path().join("vendor/util.rs"),
        "pub fn helper() {}\n",
    );
    assert_clean_tree_runs_no_test(workspace.path());
}
