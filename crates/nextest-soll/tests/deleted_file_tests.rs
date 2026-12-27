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
            "mod helper;\n\npub fn value() -> u32 {\n    helper::one()\n}\n",
        );
        write(
            &root.join(format!("crates/{name}/src/helper.rs")),
            "pub fn one() -> u32 {\n    1\n}\n",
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

fn run(workspace: &Path, base: Option<&str>) -> Output {
    let args: Vec<&str> = base.into_iter().flat_map(|base| ["--base", base]).collect();
    run_with(workspace, &args, false)
}

fn run_with(workspace: &Path, args: &[&str], ci: bool) -> Output {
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
    command.env("PATH", path).current_dir(workspace);
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    if ci {
        command.env("CI", "true");
    }
    command.args(args);
    command.output().expect("spawn cargo-nextest-soll")
}

fn assert_only_alpha_runs(output: &Output) {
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

fn delete_helper(root: &Path) {
    std::fs::remove_file(root.join("crates/alpha/src/helper.rs")).expect("deleted");
}

fn rename_helper(root: &Path) {
    std::fs::rename(
        root.join("crates/alpha/src/helper.rs"),
        root.join("crates/alpha/src/support.rs"),
    )
    .expect("renamed");
}

#[test]
fn a_deleted_file_without_base_runs_the_tests_of_its_crate() {
    let workspace = workspace();
    delete_helper(workspace.path());

    assert_only_alpha_runs(&run(workspace.path(), None));
}

#[test]
fn a_deleted_file_with_base_head_runs_the_tests_of_its_crate() {
    let workspace = workspace();
    delete_helper(workspace.path());

    assert_only_alpha_runs(&run(workspace.path(), Some("HEAD")));
}

#[test]
fn a_renamed_file_without_base_runs_the_tests_of_its_crate() {
    let workspace = workspace();
    rename_helper(workspace.path());

    assert_only_alpha_runs(&run(workspace.path(), None));
}

#[test]
fn a_renamed_file_with_base_head_runs_the_tests_of_its_crate() {
    let workspace = workspace();
    rename_helper(workspace.path());

    assert_only_alpha_runs(&run(workspace.path(), Some("HEAD")));
}

#[test]
fn a_staged_rename_without_base_runs_the_tests_of_its_crate() {
    let workspace = workspace();
    rename_helper(workspace.path());
    git(workspace.path(), &["add", "-A"]);

    assert_only_alpha_runs(&run(workspace.path(), None));
}

#[test]
fn a_staged_rename_with_base_head_runs_the_tests_of_its_crate() {
    let workspace = workspace();
    rename_helper(workspace.path());
    git(workspace.path(), &["add", "-A"]);

    assert_only_alpha_runs(&run(workspace.path(), Some("HEAD")));
}

#[test]
fn a_modified_file_still_runs_only_the_tests_of_its_crate() {
    let workspace = workspace();
    write(
        &workspace.path().join("crates/alpha/src/helper.rs"),
        "pub fn one() -> u32 {\n    1 + 0\n}\n",
    );

    assert_only_alpha_runs(&run(workspace.path(), None));
}

#[test]
fn a_deleted_file_named_by_a_path_attribute_runs_the_tests_of_its_crate() {
    let workspace = workspace();
    let root = workspace.path();
    write(
        &root.join("crates/alpha/src/lib.rs"),
        "#[path = \"gen/helper.rs\"]\nmod helper;\n\npub fn value() -> u32 {\n    helper::one()\n}\n",
    );
    write(
        &root.join("crates/alpha/src/gen/helper.rs"),
        "pub fn one() -> u32 {\n    1\n}\n",
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "path attribute"]);
    std::fs::remove_file(root.join("crates/alpha/src/gen/helper.rs")).expect("deleted");

    assert_only_alpha_runs(&run(root, None));
    assert_only_alpha_runs(&run(root, Some("HEAD")));
}

#[test]
fn a_module_that_main_resolves_to_a_mod_file_keeps_its_edge_when_the_other_file_is_deleted() {
    let workspace = workspace();
    let root = workspace.path();
    write(
        &root.join("crates/alpha/src/helper/mod.rs"),
        "mod deep;\n\npub fn one() -> u32 {\n    deep::one()\n}\n",
    );
    write(
        &root.join("crates/alpha/src/helper/deep.rs"),
        "pub fn one() -> u32 {\n    1\n}\n",
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "two files for one module"]);
    delete_helper(root);
    write(
        &root.join("crates/alpha/src/helper/deep.rs"),
        "pub fn one() -> u32 {\n    1 + 0\n}\n",
    );

    assert_only_alpha_runs(&run(root, None));
    assert_only_alpha_runs(&run(root, Some("HEAD")));
}

#[test]
fn a_file_deleted_by_a_commit_runs_the_tests_of_its_crate_in_ci_mode() {
    let workspace = workspace();
    let root = workspace.path();
    delete_helper(root);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "delete the helper"]);

    assert_only_alpha_runs(&run_with(root, &["--base", "HEAD~1"], true));
}

#[test]
fn a_deleted_file_named_by_changed_runs_the_tests_of_its_crate() {
    let workspace = workspace();
    let root = workspace.path();
    delete_helper(root);

    assert_only_alpha_runs(&run_with(
        root,
        &["--changed", "crates/alpha/src/helper.rs"],
        false,
    ));
}
