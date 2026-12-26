use std::collections::BTreeSet;
use std::process::Command;

use tempfile::TempDir;

const ROOT_BEFORE_WORKSPACE: &str = "[package]\nname = \"rootpkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[features]\ndefault = [\"gate\"]\ngate = []\n\n[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n\n[workspace.package]\nversion = \"0.1.0\"\n\n[workspace.dependencies]\nhelper = { version = \"1\", features = [\"a\"] }\n\n[profile.dev]\ndebug-assertions = true\n\n[patch.crates-io]\nhelper = { path = \"vendor/helper-a\" }\n";

const UNIT_TESTS: &str = "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";

const ALPHA_MANIFEST: &str =
    "[package]\nname = \"alpha\"\nversion.workspace = true\nedition = \"2021\"\n\n[dependencies]\nhelper = { workspace = true }\n";

fn package_files(name: &str, dir: &str, module: &str, dependency: &str) -> Vec<(String, String)> {
    vec![
        (
            format!("{dir}Cargo.toml"),
            format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{dependency}"
            ),
        ),
        (
            format!("{dir}src/lib.rs"),
            format!("mod {module};\n\npub fn run() {{}}\n"),
        ),
        (
            format!("{dir}src/{module}.rs"),
            format!("pub fn value() {{}}\n{UNIT_TESTS}"),
        ),
        (
            format!("{dir}tests/{name}_it.rs"),
            format!("use {name}::run;\n\n#[test]\nfn runs() {{\n    run();\n}}\n"),
        ),
    ]
}

fn fixture() -> Vec<(String, String)> {
    let mut files = package_files("rootpkg", "", "dep", "");
    files[0].1 = ROOT_BEFORE_WORKSPACE.to_string();
    files.extend(package_files("alpha", "crates/alpha/", "inner", ""));
    files.extend(package_files(
        "beta",
        "crates/beta/",
        "leaf",
        "\n[dependencies]\nrootpkg = { path = \"../..\" }\n",
    ));
    files.push((
        "crates/beta/src/lib.rs".to_string(),
        "mod leaf;\n\nuse rootpkg::run as root_run;\n\npub fn run() {\n    root_run();\n}\n"
            .to_string(),
    ));
    files.push((
        "crates/alpha/Cargo.toml".to_string(),
        ALPHA_MANIFEST.to_string(),
    ));
    files.push((
        "crates/alpha/build.rs".to_string(),
        "fn main() {}\n".to_string(),
    ));
    files.push((
        "vendor/helper-a/Cargo.toml".to_string(),
        "[package]\nname = \"helper\"\nversion = \"1.0.0\"\nedition = \"2021\"\n".to_string(),
    ));
    files.push((
        "Cargo.lock".to_string(),
        "version = 3\n\n[[package]]\nname = \"alpha\"\nversion = \"0.1.0\"\ndependencies = [\n \"helper\",\n]\n\n[[package]]\nname = \"beta\"\nversion = \"0.1.0\"\ndependencies = [\n \"rootpkg\",\n]\n\n[[package]]\nname = \"helper\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"rootpkg\"\nversion = \"0.1.0\"\n".to_string(),
    ));
    files.push((
        ".cargo/config.toml".to_string(),
        "[env]\nMODE = \"a\"\n".to_string(),
    ));
    files.push((
        "rust-toolchain.toml".to_string(),
        "[toolchain]\nchannel = \"1.80.0\"\n".to_string(),
    ));
    files
}

fn git(root: &std::path::Path, args: &[&str]) {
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

fn write(root: &std::path::Path, path: &str, content: &str) {
    let full = root.join(path);
    std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
    std::fs::write(full, content).unwrap();
}

fn selection(path: &str, from: &str, to: &str) -> BTreeSet<String> {
    let files = fixture();
    let repository = TempDir::new().expect("a directory");
    let root = repository.path();
    for (file, content) in &files {
        write(root, file, content);
    }
    git(root, &["init", "-q", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "init"]);

    let before = files
        .iter()
        .rev()
        .find(|(file, _)| file == path)
        .map(|(_, content)| content.clone())
        .expect("the path is in the fixture");
    assert!(before.contains(from), "{from} is not in {path}");
    write(root, path, &before.replacen(from, to, 1));

    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--base", "HEAD", "--changed", path])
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

const EVERY_TEST_FILE: [&str; 3] = [
    "tests/rootpkg_it.rs",
    "crates/alpha/tests/alpha_it.rs",
    "crates/beta/tests/beta_it.rs",
];

fn assert_selects_only(selected: &BTreeSet<String>, expected: &[&str]) {
    for file in EVERY_TEST_FILE {
        assert_eq!(
            selected.contains(file),
            expected.contains(&file),
            "{file} in {selected:?}"
        );
    }
}

fn assert_selects_every_test_file(selected: &BTreeSet<String>) {
    for file in EVERY_TEST_FILE {
        assert!(selected.contains(file), "{file} is missing in {selected:?}");
    }
}

#[test]
fn a_value_change_in_the_workspace_version_selects_the_member_that_inherits_it() {
    let selected = selection(
        "Cargo.toml",
        "[workspace.package]\nversion = \"0.1.0\"",
        "[workspace.package]\nversion = \"0.2.0\"",
    );

    assert_selects_only(&selected, &["crates/alpha/tests/alpha_it.rs"]);
}

#[test]
fn a_value_change_in_workspace_dependencies_selects_the_packages_that_reach_the_dependency() {
    let selected = selection("Cargo.toml", "features = [\"a\"]", "features = [\"b\"]");

    assert_selects_only(&selected, &["crates/alpha/tests/alpha_it.rs"]);
}

#[test]
fn a_value_change_in_profile_selects_every_test_file() {
    let selected = selection(
        "Cargo.toml",
        "debug-assertions = true",
        "debug-assertions = false",
    );

    assert_selects_every_test_file(&selected);
}

#[test]
fn a_value_change_in_patch_selects_the_packages_that_reach_the_replaced_dependency() {
    let selected = selection("Cargo.toml", "vendor/helper-a", "vendor/helper-b");

    assert_selects_only(&selected, &["crates/alpha/tests/alpha_it.rs"]);
}

#[test]
fn a_value_change_in_features_selects_the_package_and_its_dependents() {
    let selected = selection("Cargo.toml", "default = [\"gate\"]", "default = []");

    assert_selects_only(
        &selected,
        &["tests/rootpkg_it.rs", "crates/beta/tests/beta_it.rs"],
    );
}

#[test]
fn a_change_of_cargo_lock_selects_the_packages_that_reach_the_entry() {
    let selected = selection("Cargo.lock", "version = \"1.0.0\"", "version = \"1.0.1\"");

    assert_selects_only(&selected, &["crates/alpha/tests/alpha_it.rs"]);
}

#[test]
fn a_change_of_the_cargo_config_selects_every_test_file() {
    let selected = selection(".cargo/config.toml", "MODE = \"a\"", "MODE = \"b\"");

    assert_selects_every_test_file(&selected);
}

#[test]
fn a_change_of_the_toolchain_file_selects_every_test_file() {
    let selected = selection("rust-toolchain.toml", "1.80.0", "1.81.0");

    assert_selects_every_test_file(&selected);
}

#[test]
fn a_change_of_the_dependencies_of_a_member_selects_the_packages_that_reach_the_dependency() {
    let selected = selection(
        "crates/alpha/Cargo.toml",
        "helper = { workspace = true }",
        "helper = { workspace = true, features = [\"b\"] }",
    );

    assert_selects_only(&selected, &["crates/alpha/tests/alpha_it.rs"]);
}

#[test]
fn a_change_of_the_package_table_of_a_member_selects_the_member_only() {
    let selected = selection(
        "crates/alpha/Cargo.toml",
        "edition = \"2021\"",
        "edition = \"2024\"",
    );

    assert!(
        selected.contains("crates/alpha/tests/alpha_it.rs"),
        "{selected:?}"
    );
    assert!(!selected.contains("tests/rootpkg_it.rs"), "{selected:?}");
    assert!(
        !selected.contains("crates/beta/tests/beta_it.rs"),
        "{selected:?}"
    );
}

#[test]
fn a_comment_in_the_root_manifest_selects_no_test_file() {
    let selected = selection("Cargo.toml", "[profile.dev]", "# note\n[profile.dev]");

    assert!(
        !selected.iter().any(|file| file.contains("tests/")),
        "{selected:?}"
    );
}

#[test]
fn a_change_of_the_build_script_of_a_member_selects_the_member_only() {
    let selected = selection(
        "crates/alpha/build.rs",
        "fn main() {}",
        "fn main() {\n    println!(\"cargo:rustc-cfg=gate\");\n}",
    );

    assert!(
        selected.contains("crates/alpha/tests/alpha_it.rs"),
        "{selected:?}"
    );
    assert!(!selected.contains("tests/rootpkg_it.rs"), "{selected:?}");
    assert!(
        !selected.contains("crates/beta/tests/beta_it.rs"),
        "{selected:?}"
    );
}
