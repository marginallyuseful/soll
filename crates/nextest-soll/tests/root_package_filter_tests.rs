#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

use tempfile::TempDir;

const MANIFEST: (&str, &str) = (
    "Cargo.toml",
    "[package]\nname = \"rootpkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
);

const LIBRARY: [(&str, &str); 6] = [
    MANIFEST,
    (
        "src/lib.rs",
        "mod dep;\nmod other;\n\npub fn run() -> u32 {\n    dep::value() + other::value()\n}\n",
    ),
    (
        "src/dep.rs",
        "pub fn value() -> u32 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n",
    ),
    (
        "src/other.rs",
        "pub fn value() -> u32 {\n    2\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n",
    ),
    (
        "tests/it.rs",
        "use rootpkg::run;\n\n#[test]\nfn runs() {\n    assert_eq!(run(), 3);\n}\n",
    ),
    ("tests/unrelated.rs", "#[test]\nfn runs() {}\n"),
];

const BINARY: [(&str, &str); 3] = [
    MANIFEST,
    (
        "src/main.rs",
        "mod dep;\n\nfn main() {\n    println!(\"{}\", dep::value());\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n",
    ),
    ("src/dep.rs", "pub fn value() -> u32 {\n    1\n}\n"),
];

const NESTED_MODULES: [(&str, &str); 4] = [
    MANIFEST,
    (
        "src/lib.rs",
        "mod foo;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n",
    ),
    ("src/foo.rs", "mod bar;\n"),
    ("src/foo/bar.rs", "pub fn value() {}\n"),
];

const INTEGRATION_TEST_MODULES: [(&str, &str); 5] = [
    MANIFEST,
    (
        "tests/it.rs",
        "mod common;\n\n#[test]\nfn runs() {\n    common::setup();\n}\n",
    ),
    ("tests/common/mod.rs", "pub fn setup() {}\n"),
    ("tests/other.rs", "#[test]\nfn runs() {}\n"),
    ("src/lib.rs", "pub fn run() {}\n"),
];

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

fn run_with_fake_cargo(files: &[(&str, &str)], changed: &str) -> Output {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    for (path, content) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().expect("fixture path has a parent")).unwrap();
        std::fs::write(full, content).unwrap();
    }
    git(root, &["init", "-q", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "init"]);

    let bin = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let fake_cargo = bin.path().join("cargo");
    std::fs::write(&fake_cargo, "#!/bin/sh\necho \"fake-cargo $*\"\n").expect("fake cargo");
    std::fs::set_permissions(&fake_cargo, std::fs::Permissions::from_mode(0o755))
        .expect("executable");
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );

    Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"))
        .args(["--changed", changed])
        .env("PATH", path)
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

#[test]
fn a_change_of_a_lib_module_in_a_root_package_selects_the_module_tests_and_the_integration_test() {
    let output = run_with_fake_cargo(&LIBRARY, "src/dep.rs");

    assert_eq!(
        stdout_of(&output),
        "fake-cargo nextest run --no-tests=pass -E package(rootpkg) & binary(it) | package(rootpkg) & test(/^dep::/)",
        "{}",
        stderr_of(&output)
    );
    assert!(
        stderr_of(&output).contains("2 affected, 2 skipped (of 4 test targets)"),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn a_change_of_a_main_module_in_a_root_package_selects_the_tests_of_the_package() {
    let output = run_with_fake_cargo(&BINARY, "src/dep.rs");

    assert_eq!(
        stdout_of(&output),
        "fake-cargo nextest run --no-tests=pass -E package(rootpkg)",
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn a_change_of_a_nested_module_in_a_root_package_selects_the_tests_of_the_root_module() {
    let output = run_with_fake_cargo(&NESTED_MODULES, "src/foo/bar.rs");

    assert_eq!(
        stdout_of(&output),
        "fake-cargo nextest run --no-tests=pass -E package(rootpkg)",
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn a_change_of_a_module_of_an_integration_test_in_a_root_package_selects_that_test_binary() {
    let output = run_with_fake_cargo(&INTEGRATION_TEST_MODULES, "tests/common/mod.rs");

    assert_eq!(
        stdout_of(&output),
        "fake-cargo nextest run --no-tests=pass -E package(rootpkg) & binary(it)",
        "{}",
        stderr_of(&output)
    );
    assert!(
        stderr_of(&output).contains("1 affected, 1 skipped (of 2 test targets)"),
        "{}",
        stderr_of(&output)
    );
}

const INCLUDE: [(&str, &str); 5] = [
    MANIFEST,
    ("src/lib.rs", "mod inc;\nmod other;\n"),
    (
        "src/inc.rs",
        "include!(\"../shared.rs\");\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {\n        assert_eq!(super::value(), 1);\n    }\n}\n",
    ),
    ("src/other.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n"),
    ("shared.rs", "pub fn value() -> u32 {\n    1\n}\n"),
];

#[test]
fn a_change_of_a_file_pulled_in_with_include_selects_the_tests_of_the_including_module() {
    let output = run_with_fake_cargo(&INCLUDE, "shared.rs");

    assert_eq!(
        stdout_of(&output),
        "fake-cargo nextest run --no-tests=pass -E package(rootpkg) & test(/^inc::/)",
        "{}",
        stderr_of(&output)
    );
}
