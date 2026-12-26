#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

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

fn run_after_edit(path: &str, from: &str, to: &str) -> Output {
    let files = fixture();
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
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

    Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"))
        .args(["--base", "HEAD", "--changed", path])
        .env("PATH", search_path)
        .current_dir(root)
        .output()
        .expect("spawn cargo-nextest-soll")
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).to_string()
}

const EVERY_BINARY: [&str; 3] = [
    "package(rootpkg) & binary(rootpkg_it)",
    "package(alpha) & binary(alpha_it)",
    "package(beta) & binary(beta_it)",
];

fn assert_selects_only(output: &Output, expected: &[&str]) {
    let line = stdout_of(output);
    for term in EVERY_BINARY {
        assert_eq!(
            line.contains(term),
            expected.contains(&term),
            "{term} in {line:?}\n{}",
            stderr_of(output)
        );
    }
}

fn assert_selects_every_test_binary(output: &Output) {
    let line = stdout_of(output);
    for term in EVERY_BINARY {
        assert!(
            line.contains(term),
            "{term} is missing in {line:?}\n{}",
            stderr_of(output)
        );
    }
}

#[test]
fn a_value_change_in_the_workspace_version_selects_the_member_that_inherits_it() {
    let output = run_after_edit(
        "Cargo.toml",
        "[workspace.package]\nversion = \"0.1.0\"",
        "[workspace.package]\nversion = \"0.2.0\"",
    );

    assert_selects_only(&output, &["package(alpha) & binary(alpha_it)"]);
}

#[test]
fn a_value_change_in_workspace_dependencies_selects_the_packages_that_reach_the_dependency() {
    let output = run_after_edit("Cargo.toml", "features = [\"a\"]", "features = [\"b\"]");

    assert_selects_only(&output, &["package(alpha) & binary(alpha_it)"]);
}

#[test]
fn a_value_change_in_profile_selects_every_test_binary() {
    let output = run_after_edit(
        "Cargo.toml",
        "debug-assertions = true",
        "debug-assertions = false",
    );

    assert_selects_every_test_binary(&output);
}

#[test]
fn a_value_change_in_patch_selects_the_packages_that_reach_the_replaced_dependency() {
    let output = run_after_edit("Cargo.toml", "vendor/helper-a", "vendor/helper-b");

    assert_selects_only(&output, &["package(alpha) & binary(alpha_it)"]);
}

#[test]
fn a_value_change_in_features_selects_the_package_and_its_dependents() {
    let output = run_after_edit("Cargo.toml", "default = [\"gate\"]", "default = []");

    assert_selects_only(
        &output,
        &[
            "package(rootpkg) & binary(rootpkg_it)",
            "package(beta) & binary(beta_it)",
        ],
    );
}

#[test]
fn a_change_of_cargo_lock_selects_the_packages_that_reach_the_entry() {
    let output = run_after_edit("Cargo.lock", "version = \"1.0.0\"", "version = \"1.0.1\"");

    assert_selects_only(&output, &["package(alpha) & binary(alpha_it)"]);
}

#[test]
fn a_change_of_the_cargo_config_selects_every_test_binary() {
    let output = run_after_edit(".cargo/config.toml", "MODE = \"a\"", "MODE = \"b\"");

    assert_selects_every_test_binary(&output);
}

#[test]
fn a_change_of_the_toolchain_file_selects_every_test_binary() {
    let output = run_after_edit("rust-toolchain.toml", "1.80.0", "1.81.0");

    assert_selects_every_test_binary(&output);
}

#[test]
fn a_change_of_the_dependencies_of_a_member_selects_the_packages_that_reach_the_dependency() {
    let output = run_after_edit(
        "crates/alpha/Cargo.toml",
        "helper = { workspace = true }",
        "helper = { workspace = true, features = [\"b\"] }",
    );

    assert_selects_only(&output, &["package(alpha) & binary(alpha_it)"]);
}

#[test]
fn a_change_of_the_package_table_of_a_member_selects_the_member_only() {
    let output = run_after_edit(
        "crates/alpha/Cargo.toml",
        "edition = \"2021\"",
        "edition = \"2024\"",
    );

    let line = stdout_of(&output);
    assert!(
        line.contains("package(alpha) & binary(alpha_it)"),
        "{line:?}\n{}",
        stderr_of(&output)
    );
    assert!(!line.contains("package(rootpkg)"), "{line:?}");
    assert!(!line.contains("package(beta)"), "{line:?}");
}

#[test]
fn a_comment_in_the_root_manifest_selects_no_test_binary() {
    let output = run_after_edit("Cargo.toml", "[profile.dev]", "# note\n[profile.dev]");

    assert_eq!(stdout_of(&output), "", "{}", stderr_of(&output));
    assert!(
        stderr_of(&output).contains("0 affected"),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn a_change_of_the_build_script_of_a_member_selects_the_member_only() {
    let output = run_after_edit(
        "crates/alpha/build.rs",
        "fn main() {}",
        "fn main() {\n    println!(\"cargo:rustc-cfg=gate\");\n}",
    );

    let line = stdout_of(&output);
    assert!(
        line.contains("package(alpha) & binary(alpha_it)"),
        "{line:?}\n{}",
        stderr_of(&output)
    );
    assert!(!line.contains("package(rootpkg)"), "{line:?}");
    assert!(!line.contains("package(beta)"), "{line:?}");
}
