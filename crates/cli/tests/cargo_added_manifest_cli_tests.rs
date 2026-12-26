#[path = "support/cargo_deps_fixture.rs"]
mod fixture;

use std::collections::BTreeSet;
use std::process::Command;

use fixture::{edit, git, repository_from, test_file, Edit, PACKAGES};
use tempfile::TempDir;

const ADDED: &str = "extra";

fn glob_members() -> Vec<Edit> {
    vec![edit(
        "Cargo.toml",
        "members = [\"crates/app\", \"crates/corelib\", \"crates/other\"]",
        "members = [\"crates/*\"]",
    )]
}

fn repository_with_added_member(dependencies: &str, lock_dependencies: &str) -> TempDir {
    repository_with_added_member_without(&[], dependencies, lock_dependencies)
}

fn repository_with_added_member_without(
    omit: &[&str],
    dependencies: &str,
    lock_dependencies: &str,
) -> TempDir {
    let repository = repository_from(None, omit, &glob_members(), &[]);
    let root = repository.path();
    let write = |path: &str, text: &str| {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("a parent")).expect("a directory");
        std::fs::write(full, text).expect("a file");
    };
    write(
        "crates/extra/Cargo.toml",
        &format!(
            "[package]\nname = \"extra\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{dependencies}"
        ),
    );
    write("crates/extra/src/lib.rs", "pub fn run() {}\n");
    write(
        "crates/extra/tests/extra_it.rs",
        "#[test]\nfn runs() {\n    extra::run();\n}\n",
    );
    if let Ok(lock) = std::fs::read_to_string(root.join("Cargo.lock")) {
        let entry = format!(
            "[[package]]\nname = \"extra\"\nversion = \"0.1.0\"\n{lock_dependencies}\n[[package]]\nname = \"helper\""
        );
        write(
            "Cargo.lock",
            &lock.replacen("[[package]]\nname = \"helper\"", &entry, 1),
        );
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "add a member"]);
    repository
}

fn selected(repository: &TempDir) -> (BTreeSet<String>, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--task", "test", "--base", "HEAD~1"]);
    if repository.path().join("Cargo.lock").exists() {
        command.args(["--changed", "Cargo.lock"]);
    }
    let output = command
        .args(["--changed", "crates/extra/Cargo.toml"])
        .current_dir(repository.path())
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("not JSON: {error}\nstdout: {stdout}"));
    let files = json["data"]["files"]
        .as_array()
        .expect("files")
        .iter()
        .map(|file| file["path"].as_str().expect("path").to_string())
        .collect();
    let deopts = json["data"]["deopts"].to_string();
    (files, deopts)
}

fn packages(files: &BTreeSet<String>) -> BTreeSet<&'static str> {
    PACKAGES
        .into_iter()
        .filter(|package| files.contains(&test_file(package)))
        .collect()
}

#[test]
fn a_new_member_manifest_selects_the_new_member_and_nothing_else() {
    let repository = repository_with_added_member("", "");
    let (files, deopts) = selected(&repository);
    assert!(
        files.contains(&format!("crates/{ADDED}/tests/{ADDED}_it.rs")),
        "deopts: {deopts}"
    );
    assert_eq!(packages(&files), BTreeSet::new(), "deopts: {deopts}");
}

#[test]
fn control_a_new_member_does_not_select_a_member_that_it_does_not_reach() {
    let repository = repository_with_added_member(
        "\n[dependencies]\ncorelib = { path = \"../corelib\" }\n",
        "dependencies = [\n \"corelib\",\n]\n",
    );
    let (files, deopts) = selected(&repository);
    assert!(
        files.contains(&format!("crates/{ADDED}/tests/{ADDED}_it.rs")),
        "deopts: {deopts}"
    );
    let unrelated: BTreeSet<&str> = ["other", "rootpkg"].into_iter().collect();
    assert!(
        packages(&files).is_disjoint(&unrelated),
        "selected: {:?}, deopts: {deopts}",
        packages(&files)
    );
}

#[test]
fn a_new_member_manifest_in_a_workspace_without_a_lock_selects_the_new_member_and_nothing_else() {
    let repository = repository_with_added_member_without(&["Cargo.lock"], "", "");
    let (files, deopts) = selected(&repository);
    assert!(
        files.contains(&format!("crates/{ADDED}/tests/{ADDED}_it.rs")),
        "deopts: {deopts}"
    );
    assert_eq!(packages(&files), BTreeSet::new(), "deopts: {deopts}");
}
