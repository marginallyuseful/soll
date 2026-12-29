use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const FILES: [(&str, &str); 7] = [
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
    ),
    (
        "crates/corex/Cargo.toml",
        "[package]\nname = \"corex\"\nversion = \"0.1.0\"\nedition = \"2021\"\ndescription = \"alpha\"\n",
    ),
    (
        "crates/corex/src/lib.rs",
        "pub const DESCRIPTION: &str = env!(\"CARGO_PKG_DESCRIPTION\");\n",
    ),
    (
        "crates/top/Cargo.toml",
        "[package]\nname = \"top\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ncorex = { path = \"../corex\" }\n",
    ),
    (
        "crates/top/src/lib.rs",
        "pub fn description() -> &'static str {\n    corex::DESCRIPTION\n}\n",
    ),
    (
        "crates/plain/Cargo.toml",
        "[package]\nname = \"plain\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    ("crates/plain/src/lib.rs", "pub fn nothing() {}\n"),
];

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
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

fn write(root: &Path, path: &str, content: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
    std::fs::write(full, content).unwrap();
}

fn init_repository(root: &Path) {
    for (file, content) in FILES {
        write(root, file, content);
    }
    git(root, &["init", "-q", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "init"]);
}

fn affected_files(root: &Path, changed: &str) -> BTreeSet<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "soll output was not valid JSON: {error}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    json["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path is a string").to_string())
        .collect()
}

#[test]
fn a_changed_member_manifest_selects_the_dependent_that_names_the_crate_by_a_qualified_path() {
    let repository = TempDir::new().expect("a directory");
    let root = repository.path();
    init_repository(root);
    write(
        root,
        "crates/corex/Cargo.toml",
        &FILES[1].1.replace("alpha", "beta"),
    );

    let files = affected_files(root, "crates/corex/Cargo.toml");

    assert!(files.contains("crates/corex/src/lib.rs"), "{files:?}");
    assert!(files.contains("crates/top/src/lib.rs"), "{files:?}");
    assert!(!files.contains("crates/plain/src/lib.rs"), "{files:?}");
}

#[test]
fn a_committed_manifest_change_in_a_clone_without_a_parent_selects_every_file() {
    let origin = TempDir::new().expect("a directory");
    init_repository(origin.path());
    write(
        origin.path(),
        "crates/corex/Cargo.toml",
        &FILES[1].1.replace("alpha", "beta"),
    );
    git(origin.path(), &["commit", "-q", "-a", "-m", "change"]);
    let clones = TempDir::new().expect("a directory");
    let clone = clones.path().join("clone");
    let status = Command::new("git")
        .args(["clone", "-q", "--depth", "1"])
        .arg(format!("file://{}", origin.path().display()))
        .arg(&clone)
        .status()
        .expect("git clone runs");
    assert!(status.success());

    let files = affected_files(&clone, "crates/corex/Cargo.toml");

    assert!(files.contains("crates/top/src/lib.rs"), "{files:?}");
    assert!(files.contains("crates/plain/src/lib.rs"), "{files:?}");
}

#[test]
fn a_changed_patch_target_without_a_named_dependent_selects_every_file() {
    let repository = TempDir::new().expect("a directory");
    let root = repository.path();
    let manifest = "[package]\nname = \"hidden\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    write(root, "vendor/hidden/Cargo.toml", manifest);
    write(root, "vendor/hidden/src/lib.rs", "pub fn nothing() {}\n");
    init_repository(root);
    write(
        root,
        "Cargo.toml",
        &format!(
            "{}\n[patch.crates-io]\nhidden = {{ path = \"vendor/hidden\" }}\n",
            FILES[0].1
        ),
    );
    git(root, &["commit", "-q", "-a", "-m", "patch"]);
    write(
        root,
        "vendor/hidden/Cargo.toml",
        &manifest.replace("0.1.0", "0.1.1"),
    );

    let files = affected_files(root, "vendor/hidden/Cargo.toml");

    assert!(files.contains("crates/plain/src/lib.rs"), "{files:?}");
}

#[test]
fn a_build_script_of_an_excluded_workspace_selects_its_dependents() {
    let repository = TempDir::new().expect("a directory");
    let root = repository.path();
    init_repository(root);
    for (file, content) in [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"rust\"]\nresolver = \"2\"\n",
        ),
        (
            "rust/Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\"]\nresolver = \"2\"\n",
        ),
        (
            "rust/a/Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        ("rust/a/build.rs", "fn main() {}\n"),
        ("rust/a/src/lib.rs", "pub fn a() {}\n"),
        (
            "rust/b/Cargo.toml",
            "[package]\nname = \"b\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\na = { path = \"../a\" }\n",
        ),
        ("rust/b/src/lib.rs", "pub fn b() {}\n"),
    ] {
        write(root, file, content);
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "rust workspace"]);
    write(root, "rust/a/build.rs", "fn main() { println!(); }\n");

    let files = affected_files(root, "rust/a/build.rs");

    assert!(files.contains("rust/b/src/lib.rs"), "{files:?}");
}
