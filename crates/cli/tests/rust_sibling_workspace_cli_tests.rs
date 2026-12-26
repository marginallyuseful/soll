use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const APP_LIB: &str = "app/crates/app/src/lib.rs";
const SHARED_LIB: &str = "shared/crates/shared/src/lib.rs";

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    std::fs::write(file, content).expect("a fixture file");
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .output()
        .expect("git runs");
    assert!(output.status.success(), "git {args:?}");
}

fn sibling_workspaces() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    write(
        root,
        "app/Cargo.toml",
        "[workspace]\nmembers = [\"crates/app\"]\nresolver = \"2\"\n",
    );
    write(
        root,
        "app/crates/app/Cargo.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [dependencies]\nshared = { path = \"../../../shared/crates/shared\" }\n",
    );
    write(
        root,
        APP_LIB,
        "use shared::value as shared_value;\n\npub fn run() -> u32 {\n    shared_value()\n}\n\n\
         #[cfg(test)]\nmod tests {\n    #[test]\n    fn runs() {\n        assert_eq!(super::run(), 1);\n    }\n}\n",
    );
    write(
        root,
        "shared/Cargo.toml",
        "[workspace]\nmembers = [\"crates/shared\"]\nresolver = \"2\"\n",
    );
    write(
        root,
        "shared/crates/shared/Cargo.toml",
        "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(root, SHARED_LIB, "pub fn value() -> u32 {\n    1\n}\n");
    git(root, &["init", "-q"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "synthetic fixture"]);
    repository
}

fn soll(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn affected_files(root: &Path, changed: &str) -> Vec<String> {
    let envelope = soll(root, &["affected", "--changed", changed]);
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn a_path_dependency_into_a_sibling_workspace_selects_the_dependent() {
    let repository = sibling_workspaces();

    let files = affected_files(repository.path(), SHARED_LIB);

    assert!(files.iter().any(|file| file == APP_LIB), "{files:?}");
}

#[test]
fn a_use_of_a_sibling_workspace_crate_resolves_to_its_source() {
    let repository = sibling_workspaces();

    let envelope = soll(repository.path(), &["inspect", APP_LIB]);
    let targets: Vec<&str> = envelope["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["from"] == APP_LIB && edge["kind"] == "Resolved")
        .filter_map(|edge| edge["to"].as_str())
        .collect();

    assert_eq!(targets, vec![SHARED_LIB]);
}

#[test]
fn a_change_in_the_sibling_workspace_selects_no_unrelated_file() {
    let repository = sibling_workspaces();

    let files = affected_files(repository.path(), APP_LIB);

    assert_eq!(files, vec![APP_LIB.to_string()]);
}
