#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const MEMBER_LIB: &str =
    "pub fn run() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("directory");
    std::fs::write(path, content).expect("file");
}

fn member_manifest(extra: &str) -> String {
    format!("[package]\nname = \"x\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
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

fn run_with_fake_cargo(workspace: &Path, args: &[&str]) -> Output {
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
    Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"))
        .args(args)
        .env("PATH", path)
        .current_dir(workspace)
        .output()
        .expect("spawn cargo-nextest-soll")
}

fn outside_member_workspace() -> (TempDir, std::path::PathBuf) {
    let outer = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let workspace = outer.path().join("ws");
    write(
        &workspace.join("Cargo.toml"),
        "[workspace]\nmembers = [\"../x\"]\nresolver = \"2\"\n",
    );
    write(
        &outer.path().join("x/Cargo.toml"),
        &member_manifest("workspace = \"../ws\"\n"),
    );
    write(&outer.path().join("x/src/lib.rs"), MEMBER_LIB);
    git(&workspace, &["init", "-q"]);
    git(&workspace, &["add", "-A"]);
    git(&workspace, &["commit", "-qm", "base"]);
    (outer, workspace)
}

#[test]
fn a_changed_file_of_a_member_outside_the_root_runs_the_full_suite_with_a_message() {
    let (outer, workspace) = outside_member_workspace();

    let output = run_with_fake_cargo(&workspace, &["--changed", "../x/src/lib.rs"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("falling back to full suite"), "{stderr}");
    let member = outer.path().join("x");
    assert!(stderr.contains(&member.display().to_string()), "{stderr}");
    assert!(stderr.contains("outside the soll root"), "{stderr}");
    assert_eq!(
        stdout.trim(),
        "fake-cargo nextest run --workspace",
        "{stdout}"
    );
}

#[test]
fn a_workspace_with_a_member_outside_the_root_runs_the_full_suite_without_a_change() {
    let (_outer, workspace) = outside_member_workspace();

    let output = run_with_fake_cargo(&workspace, &["--base", "HEAD"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("falling back to full suite"), "{stderr}");
    assert_eq!(
        stdout.trim(),
        "fake-cargo nextest run --workspace",
        "{stdout}"
    );
}

#[test]
fn a_member_below_the_root_keeps_its_filter() {
    let root = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    write(
        &root.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"x\"]\nresolver = \"2\"\n",
    );
    write(&root.path().join("x/Cargo.toml"), &member_manifest(""));
    write(&root.path().join("x/src/lib.rs"), MEMBER_LIB);
    git(root.path(), &["init", "-q"]);
    git(root.path(), &["add", "-A"]);
    git(root.path(), &["commit", "-qm", "base"]);

    let output = run_with_fake_cargo(root.path(), &["--changed", "x/src/lib.rs"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(!stderr.contains("falling back"), "{stderr}");
    assert!(stdout.contains("-E package(x)"), "{stdout}");
}

fn root_package_with_outside_member() -> (TempDir, std::path::PathBuf) {
    let outer = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let workspace = outer.path().join("ws");
    write(
        &workspace.join("Cargo.toml"),
        &format!(
            "{}[workspace]\nmembers = [\"../x\"]\nresolver = \"2\"\n",
            member_manifest("").replace("name = \"x\"", "name = \"root\"")
        ),
    );
    write(&workspace.join("src/lib.rs"), MEMBER_LIB);
    write(
        &outer.path().join("x/Cargo.toml"),
        &member_manifest("workspace = \"../ws\"\n"),
    );
    write(&outer.path().join("x/src/lib.rs"), MEMBER_LIB);
    git(&workspace, &["init", "-q"]);
    git(&workspace, &["add", "-A"]);
    git(&workspace, &["commit", "-qm", "base"]);
    (outer, workspace)
}

#[test]
fn the_full_suite_of_a_root_package_with_an_outside_member_covers_the_workspace() {
    let (_outer, workspace) = root_package_with_outside_member();

    let output = run_with_fake_cargo(&workspace, &["--changed", "../x/src/lib.rs"]);

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("falling back to full suite"), "{stderr}");
    assert_eq!(
        stdout.trim(),
        "fake-cargo nextest run --workspace",
        "{stdout}"
    );
}

#[test]
fn the_full_suite_fallback_does_not_repeat_a_workspace_flag_of_the_caller() {
    let (_outer, workspace) = root_package_with_outside_member();

    let output = run_with_fake_cargo(
        &workspace,
        &["--changed", "../x/src/lib.rs", "--", "--workspace"],
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert_eq!(
        stdout.trim(),
        "fake-cargo nextest run --workspace",
        "{stdout}"
    );
}
