#[path = "support/cargo_deps_fixture.rs"]
mod fixture;

use std::collections::BTreeSet;
use std::process::Command;

use fixture::{changed_paths, edit, remove, repository_from, test_file, Edit, PACKAGES};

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

fn packages(task: Option<&str>, edits: &[Edit]) -> BTreeSet<&'static str> {
    let repository = repository_from(None, &[], &base_edits(), edits);
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.arg("affected");
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    command.args(["--base", "HEAD"]);
    for path in changed_paths(edits) {
        command.args(["--changed", path]);
    }
    let output = command
        .current_dir(repository.path())
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let files: BTreeSet<String> = json["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path is a string").to_string())
        .collect();
    PACKAGES
        .into_iter()
        .filter(|package| files.contains(&test_file(package)))
        .collect()
}

fn assert_in_both_tasks(edits: &[Edit], expected: &[&str]) {
    let expected: BTreeSet<&str> = expected.iter().copied().collect();
    for task in [Some("test"), None] {
        assert_eq!(packages(task, edits), expected, "task {task:?}");
    }
}

#[test]
fn a_deleted_file_with_a_dependency_change_selects_the_union_of_both() {
    assert_in_both_tasks(
        &[remove(HELPER), dependency_feature()],
        &["app", "corelib", "other"],
    );
}

#[test]
fn a_renamed_file_with_a_dependency_change_selects_the_union_of_both() {
    assert_in_both_tasks(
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
    assert_in_both_tasks(&[remove(HELPER)], &["other"]);
}

#[test]
fn control_a_dependency_change_alone_selects_its_dependents() {
    assert_in_both_tasks(&[dependency_feature()], &["app", "corelib"]);
}
