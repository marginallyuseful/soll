#![cfg(unix)]

#[path = "../../cli/tests/support/cargo_deps_fixture.rs"]
mod fixture;

use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

use fixture::{changed_paths, edit, repository, Edit, PACKAGES};
use tempfile::TempDir;

fn run(edits: &[Edit]) -> Output {
    let repository = repository(Some(env!("CARGO_TARGET_TMPDIR")), edits);
    let bin = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let fake_cargo = bin.path().join("cargo");
    std::fs::write(&fake_cargo, "#!/bin/sh\necho \"fake-cargo $*\"\n").expect("fake cargo");
    std::fs::set_permissions(&fake_cargo, std::fs::Permissions::from_mode(0o755))
        .expect("executable");
    let search_path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"));
    command.args(["--base", "HEAD"]);
    for path in changed_paths(edits) {
        command.args(["--changed", path]);
    }
    command
        .env("PATH", search_path)
        .current_dir(repository.path())
        .output()
        .expect("spawn cargo-nextest-soll")
}

fn selected(output: &Output) -> Vec<&'static str> {
    let line = String::from_utf8_lossy(&output.stdout).to_string();
    if !line.contains(" -E ") {
        let skipped = String::from_utf8_lossy(&output.stderr).contains(" 0 affected");
        return if skipped {
            Vec::new()
        } else {
            PACKAGES.to_vec()
        };
    }
    PACKAGES
        .into_iter()
        .filter(|package| line.contains(&format!("package({package})")))
        .collect()
}

fn assert_selects(edits: &[Edit], expected: &[&str]) {
    let output = run(edits);
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    let mut found = selected(&output);
    found.sort_unstable();
    assert_eq!(
        found,
        expected,
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn rule1_a_lock_entry_selects_the_members_that_reach_it() {
    assert_selects(
        &[edit(
            "Cargo.lock",
            "name = \"ext_t\"\nversion = \"1.0.0\"",
            "name = \"ext_t\"\nversion = \"1.0.1\"",
        )],
        &["app", "corelib"],
    );
}

#[test]
fn rule2_a_feature_of_a_dependency_selects_the_members_that_reach_it() {
    assert_selects(
        &[edit(
            "crates/corelib/Cargo.toml",
            "ext_b = \"1\"",
            "ext_b = { version = \"1\", features = [\"x\"] }",
        )],
        &["app", "corelib"],
    );
}

#[test]
fn rule3_a_version_of_the_root_package_selects_it_and_its_dependents() {
    assert_selects(
        &[
            edit(
                "Cargo.toml",
                "name = \"rootpkg\"\nversion = \"0.1.0\"",
                "name = \"rootpkg\"\nversion = \"0.1.1\"",
            ),
            edit(
                "Cargo.lock",
                "name = \"rootpkg\"\nversion = \"0.1.0\"",
                "name = \"rootpkg\"\nversion = \"0.1.1\"",
            ),
        ],
        &["app", "rootpkg"],
    );
}

#[test]
fn rule4_control_a_clippy_lint_of_the_workspace_selects_nothing() {
    assert_selects(
        &[edit(
            "Cargo.toml",
            "dbg_macro = \"warn\"",
            "dbg_macro = \"deny\"",
        )],
        &[],
    );
}

#[test]
fn rule4_a_manifest_that_does_not_parse_selects_all_and_prints_the_reason() {
    let edits = [edit(
        "crates/corelib/Cargo.toml",
        "[dependencies]",
        "[dependencies",
    )];
    let output = run(&edits);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(" 0 skipped"), "stderr: {stderr}");
    assert!(
        stderr.contains("nextest-soll: deopt") && stderr.contains("a manifest does not parse"),
        "stderr: {stderr}"
    );
}

#[test]
fn rule4_a_lock_that_does_not_resolve_selects_all_and_prints_the_reason() {
    let edits = [edit("Cargo.lock", "\"ext_t\",\n]", "\"ext_missing\",\n]")];
    let output = run(&edits);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("nextest-soll: deopt") && stderr.contains("ext_missing"),
        "stderr: {stderr}"
    );
}

#[test]
fn a_changed_npm_manifest_or_lock_selects_no_rust_test() {
    for path in ["package.json", "bun.lock", "pnpm-lock.yaml"] {
        assert_selects(&[edit(path, "", "{}\n")], &[]);
    }
}

#[test]
fn control_a_changed_cargo_config_still_selects_every_package() {
    assert_selects(
        &[edit(".cargo/config.toml", "MODE = \"a\"", "MODE = \"b\"")],
        &PACKAGES,
    );
}
