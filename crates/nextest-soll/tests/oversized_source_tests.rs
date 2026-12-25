#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const SMALL_TESTS: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn only_test() {}\n}\n";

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

fn run_in_workspace(files: &[(&str, String)], changed: &str) -> Output {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    let mut all_files: Vec<(&str, String)> = vec![
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n".to_owned(),
        ),
        (
            "crates/alpha/Cargo.toml",
            "[package]\nname = \"alpha-pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n".to_owned(),
        ),
    ];
    all_files.extend(files.iter().map(|(path, content)| (*path, content.clone())));
    for (path, content) in &all_files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent")).expect("directories");
        std::fs::write(file, content).expect("a file");
    }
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

fn run_with_fake_cargo(big_source: &str, changed: &str) -> Output {
    run_in_workspace(
        &[
            (
                "crates/alpha/src/lib.rs",
                "mod big;\nmod small;\n".to_owned(),
            ),
            ("crates/alpha/src/big.rs", big_source.to_owned()),
            ("crates/alpha/src/small.rs", SMALL_TESTS.to_owned()),
        ],
        changed,
    )
}

fn big_source_with_test() -> String {
    format!(
        "#[cfg(test)]\nmod tests {{\n    #[test]\n    fn only_test() {{}}\n}}\n\n// {}\n",
        "x".repeat(BIG_SOURCE_BYTES)
    )
}

#[test]
fn a_changed_source_file_above_the_parse_limit_runs_its_package_and_warns() {
    let output = run_with_fake_cargo(&big_source_with_test(), "crates/alpha/src/big.rs");

    let stdout = selected(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert_eq!(
        stdout,
        "fake-cargo nextest run -p alpha-pkg --no-tests=pass -E package(alpha-pkg)",
        "{stdout}\n{stderr}"
    );
    assert!(
        stderr.contains("warning: crates/alpha/src/big.rs"),
        "{stderr}"
    );
}

#[test]
fn a_changed_source_file_within_the_parse_limit_runs_its_module_without_warning() {
    let output = run_with_fake_cargo("pub fn big() {}\n", "crates/alpha/src/small.rs");

    let stdout = selected(&output);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert_eq!(
        stdout,
        "fake-cargo nextest run -p alpha-pkg --no-tests=pass -E package(alpha-pkg) & test(/^small::/)",
        "{stdout}\n{stderr}"
    );
    assert!(!stderr.contains("warning"), "{stderr}");
}

const HELPER_WITH_TEST: &str = "pub fn helper() {}\n\n#[test]\nfn helper_runs() {}\n";

fn pad_above_the_parse_limit(source: &str) -> String {
    format!("{source}\n// {}\n", "x".repeat(BIG_SOURCE_BYTES))
}

fn integration_files() -> Vec<(&'static str, String)> {
    vec![
        ("crates/alpha/src/lib.rs", "pub fn lib() {}\n".to_owned()),
        (
            "crates/alpha/tests/it.rs",
            "mod common;\n#[test]\nfn it_runs() {\n    common::helper();\n}\n".to_owned(),
        ),
        (
            "crates/alpha/tests/other.rs",
            "mod common;\n#[test]\nfn other_runs() {\n    common::helper();\n}\n".to_owned(),
        ),
        (
            "crates/alpha/tests/unrelated.rs",
            "#[test]\nfn unrelated_runs() {}\n".to_owned(),
        ),
        (
            "crates/alpha/tests/common/mod.rs",
            "pub fn helper() {}\n".to_owned(),
        ),
        ("crates/alpha/benches/b.rs", HELPER_WITH_TEST.to_owned()),
        ("crates/alpha/examples/e.rs", HELPER_WITH_TEST.to_owned()),
    ]
}

fn with_file(
    files: Vec<(&'static str, String)>,
    path: &str,
    content: String,
) -> Vec<(&'static str, String)> {
    files
        .into_iter()
        .map(|(file, old)| {
            if file == path {
                (file, content.clone())
            } else {
                (file, old)
            }
        })
        .collect()
}

fn selected(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .split(' ')
        .map(|word| match word.split_once('#') {
            Some((source, name)) if source.starts_with("path+file://") => name,
            _ => word,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn warnings(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| line.contains("warning"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn a_changed_test_helper_runs_the_test_binaries_that_import_it() {
    let output = run_in_workspace(&integration_files(), "crates/alpha/tests/common/mod.rs");

    assert_eq!(
        selected(&output),
        "fake-cargo nextest run -p alpha-pkg --no-tests=pass -E package(alpha-pkg) & binary(it) | package(alpha-pkg) & binary(other)"
    );
    assert_eq!(warnings(&output), "");
}

#[test]
fn a_changed_bench_file_with_a_test_runs_its_package() {
    let output = run_in_workspace(&integration_files(), "crates/alpha/benches/b.rs");

    assert_eq!(
        selected(&output),
        "fake-cargo nextest run -p alpha-pkg --no-tests=pass -E package(alpha-pkg)"
    );
    assert_eq!(warnings(&output), "");
}

#[test]
fn a_changed_example_file_with_a_test_runs_its_package() {
    let output = run_in_workspace(&integration_files(), "crates/alpha/examples/e.rs");

    assert_eq!(
        selected(&output),
        "fake-cargo nextest run -p alpha-pkg --no-tests=pass -E package(alpha-pkg)"
    );
    assert_eq!(warnings(&output), "");
}

#[test]
fn a_changed_bench_file_without_a_test_selects_nothing() {
    let files = with_file(
        integration_files(),
        "crates/alpha/benches/b.rs",
        "fn main() {}\n".to_owned(),
    );
    let output = run_in_workspace(&files, "crates/alpha/benches/b.rs");

    assert_eq!(selected(&output), "");
}

#[test]
fn an_oversized_bench_file_runs_its_package_and_the_warning_says_so() {
    let files = with_file(
        integration_files(),
        "crates/alpha/benches/b.rs",
        pad_above_the_parse_limit(HELPER_WITH_TEST),
    );
    let output = run_in_workspace(&files, "crates/alpha/benches/b.rs");

    assert_eq!(
        selected(&output),
        "fake-cargo nextest run -p alpha-pkg --no-tests=pass -E package(alpha-pkg)"
    );
    assert_eq!(
        warnings(&output),
        "nextest-soll: warning: crates/alpha/benches/b.rs is above 2097152 bytes or deeper than 512 syntax levels, so soll sees none of its tests; running every test of its package"
    );
}

#[test]
fn an_oversized_test_binary_root_runs_only_its_binary_and_the_warning_says_so() {
    let files = with_file(
        integration_files(),
        "crates/alpha/tests/it.rs",
        pad_above_the_parse_limit("#[test]\nfn it_runs() {}\n"),
    );
    let output = run_in_workspace(&files, "crates/alpha/tests/it.rs");

    assert_eq!(
        selected(&output),
        "fake-cargo nextest run -p alpha-pkg --no-tests=pass -E package(alpha-pkg) & binary(it)"
    );
    assert_eq!(
        warnings(&output),
        "nextest-soll: warning: crates/alpha/tests/it.rs is above 2097152 bytes or deeper than 512 syntax levels, so soll sees none of its tests; running only its test binary"
    );
}

#[test]
fn an_oversized_test_helper_runs_the_binaries_that_import_it_and_the_warning_says_so() {
    let files = with_file(
        integration_files(),
        "crates/alpha/tests/common/mod.rs",
        pad_above_the_parse_limit("pub fn helper() {}\n"),
    );
    let output = run_in_workspace(&files, "crates/alpha/tests/common/mod.rs");

    assert_eq!(
        selected(&output),
        "fake-cargo nextest run -p alpha-pkg --no-tests=pass -E package(alpha-pkg) & binary(it) | package(alpha-pkg) & binary(other)"
    );
    assert_eq!(
        warnings(&output),
        "nextest-soll: warning: crates/alpha/tests/common/mod.rs is above 2097152 bytes or deeper than 512 syntax levels, so soll sees none of its tests; it has no filter of its own, so only the tests of the files that import it run"
    );
}

#[test]
fn an_oversized_source_file_warning_says_that_every_test_of_the_package_runs() {
    let output = run_with_fake_cargo(&big_source_with_test(), "crates/alpha/src/big.rs");

    assert_eq!(
        warnings(&output),
        "nextest-soll: warning: crates/alpha/src/big.rs is above 2097152 bytes or deeper than 512 syntax levels, so soll sees none of its tests; running every test of its package"
    );
}

#[test]
fn a_changed_source_file_that_is_too_deep_runs_its_package_and_warns() {
    let deep = format!(
        "#[cfg(test)]\nmod tests {{\n    #[test]\n    fn only_test() {{}}\n}}\nfn f(b: B) {{ b{}; }}\n",
        ".a()".repeat(30_000)
    );
    let output = run_with_fake_cargo(&deep, "crates/alpha/src/big.rs");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        selected(&output),
        "fake-cargo nextest run -p alpha-pkg --no-tests=pass -E package(alpha-pkg)"
    );
    assert_eq!(
        warnings(&output),
        "nextest-soll: warning: crates/alpha/src/big.rs is above 2097152 bytes or deeper than 512 syntax levels, so soll sees none of its tests; running every test of its package"
    );
}
