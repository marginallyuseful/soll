#![cfg(unix)]

#[path = "../../cli/tests/support/cargo_deps_fixture.rs"]
mod fixture;

use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

use fixture::{changed_paths, edit, remove, repository_from, Edit, PACKAGES};
use tempfile::TempDir;

const HELPER: &str = "crates/other/src/helper.rs";
const MOVED: &str = "crates/other/src/support.rs";
const HELPER_BODY: &str = "pub fn one() -> u32 {\n    1\n}\n";

fn base_edits() -> Vec<Edit> {
    vec![
        edit(
            "crates/other/src/lib.rs",
            "pub fn run() {}",
            "mod helper;\n\npub fn run() {\n    helper::one();\n}",
        ),
        edit(HELPER, "", HELPER_BODY),
    ]
}

fn dependency_feature() -> Edit {
    edit(
        "crates/corelib/Cargo.toml",
        "ext_b = \"1\"",
        "ext_b = { version = \"1\", features = [\"x\"] }",
    )
}

fn run(edits: &[Edit]) -> Output {
    let repository = repository_from(Some(env!("CARGO_TARGET_TMPDIR")), &[], &base_edits(), edits);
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
fn a_deleted_file_with_a_dependency_change_selects_the_union_of_both() {
    assert_selects(
        &[remove(HELPER), dependency_feature()],
        &["app", "corelib", "other"],
    );
}

#[test]
fn a_renamed_file_with_a_dependency_change_selects_the_union_of_both() {
    assert_selects(
        &[
            remove(HELPER),
            edit(MOVED, "", HELPER_BODY),
            dependency_feature(),
        ],
        &["app", "corelib", "other"],
    );
}

#[test]
fn control_a_deleted_file_alone_selects_its_package() {
    assert_selects(&[remove(HELPER)], &["other"]);
}

#[test]
fn control_a_renamed_file_alone_selects_its_package() {
    assert_selects(&[remove(HELPER), edit(MOVED, "", HELPER_BODY)], &["other"]);
}

#[test]
fn control_a_dependency_change_alone_selects_its_dependents() {
    assert_selects(&[dependency_feature()], &["app", "corelib"]);
}
