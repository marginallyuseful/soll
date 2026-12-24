#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const BIG_SOURCE_BYTES: usize = 2 * 1024 * 1024 + 1024;

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
        .args(args)
        .current_dir(repository)
        .status()
        .expect("git runs");
    assert!(status.success());
}

fn run_with_fake_cargo(big_source: &str, changed: &str) -> Output {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    std::fs::create_dir_all(root.join("src")).expect("src");
    std::fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"alpha-pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .expect("Cargo.toml");
    std::fs::write(root.join("src/lib.rs"), "mod big;\nmod small;\n").expect("lib.rs");
    std::fs::write(root.join("src/big.rs"), big_source).expect("big.rs");
    std::fs::write(
        root.join("src/small.rs"),
        "#[cfg(test)]\nmod tests {\n    #[test]\n    fn only_test() {}\n}\n",
    )
    .expect("small.rs");
    git(root, &["init", "-q"]);
    git(root, &["add", "-A"]);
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

fn big_source_with_test() -> String {
    format!(
        "#[cfg(test)]\nmod tests {{\n    #[test]\n    fn only_test() {{}}\n}}\n\n// {}\n",
        "x".repeat(BIG_SOURCE_BYTES)
    )
}

#[test]
fn a_changed_source_file_above_the_parse_limit_runs_its_package_and_warns() {
    let output = run_with_fake_cargo(&big_source_with_test(), "src/big.rs");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert_eq!(
        stdout.trim(),
        "fake-cargo nextest run --no-tests=pass -E package(alpha-pkg)",
        "{stdout}\n{stderr}"
    );
    assert!(
        stderr.contains("warning: src/big.rs is above the parse limit"),
        "{stderr}"
    );
}

#[test]
fn a_changed_source_file_within_the_parse_limit_runs_its_module_without_warning() {
    let output = run_with_fake_cargo("pub fn big() {}\n", "src/small.rs");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert_eq!(
        stdout.trim(),
        "fake-cargo nextest run --no-tests=pass -E package(alpha-pkg) & test(/^small::/)",
        "{stdout}\n{stderr}"
    );
    assert!(!stderr.contains("warning"), "{stderr}");
}
