#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

use tempfile::TempDir;

const ROOT_PACKAGE: &str =
    "[package]\nname = \"rootpkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";

const UNIT_TESTS: &str = "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";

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

fn root_files(workspace: &str) -> Vec<(String, String)> {
    let mut files = package_files("rootpkg", "", "dep", "");
    files[0].1 = format!("{ROOT_PACKAGE}\n{workspace}");
    files
}

fn members(workspace: &str) -> Vec<(String, String)> {
    let mut files = root_files(workspace);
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

fn run_with_fake_cargo(files: &[(String, String)], changed: &str) -> Output {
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

fn filter_terms(output: &Output) -> Vec<String> {
    let line = stdout_of(output);
    let expression = line
        .split(" -E ")
        .nth(1)
        .unwrap_or_else(|| panic!("no filter in {line:?}\n{}", stderr_of(output)));
    let mut terms: Vec<String> = expression.split(" | ").map(str::to_string).collect();
    terms.sort();
    terms
}

fn terms(list: &[&str]) -> Vec<String> {
    let mut terms: Vec<String> = list.iter().map(|term| term.to_string()).collect();
    terms.sort();
    terms
}

const ROOT_MODULE_FILTER: [&str; 3] = [
    "package(rootpkg) & binary(rootpkg_it)",
    "package(rootpkg) & test(/^dep::/)",
    "package(beta) & binary(beta_it)",
];

const ALPHA_MODULE_FILTER: [&str; 2] = [
    "package(alpha) & binary(alpha_it)",
    "package(alpha) & test(/^inner::/)",
];

#[test]
fn a_change_of_a_root_module_selects_the_root_tests_and_the_dependent_member() {
    let files = members("[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n");

    let output = run_with_fake_cargo(&files, "src/dep.rs");

    assert_eq!(
        filter_terms(&output),
        terms(&ROOT_MODULE_FILTER),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn a_change_of_a_member_module_keeps_the_selection_of_the_member() {
    let files = members("[workspace]\nmembers = [\"crates/alpha\", \"crates/beta\"]\n");

    let output = run_with_fake_cargo(&files, "crates/alpha/src/inner.rs");

    assert_eq!(
        filter_terms(&output),
        terms(&ALPHA_MODULE_FILTER),
        "{}",
        stderr_of(&output)
    );
}

#[test]
fn glob_members_keep_the_root_package_in_the_filter() {
    let files = members("[workspace]\nmembers = [\"crates/*\"]\n");

    let root = run_with_fake_cargo(&files, "src/dep.rs");
    let member = run_with_fake_cargo(&files, "crates/alpha/src/inner.rs");

    assert_eq!(
        filter_terms(&root),
        terms(&ROOT_MODULE_FILTER),
        "{}",
        stderr_of(&root)
    );
    assert_eq!(
        filter_terms(&member),
        terms(&ALPHA_MODULE_FILTER),
        "{}",
        stderr_of(&member)
    );
}

#[test]
fn members_that_name_the_root_as_a_dot_keep_one_root_package_in_the_filter() {
    let files = members("[workspace]\nmembers = [\".\", \"crates/alpha\", \"crates/beta\"]\n");

    let root = run_with_fake_cargo(&files, "src/dep.rs");
    let member = run_with_fake_cargo(&files, "crates/alpha/src/inner.rs");

    assert_eq!(
        filter_terms(&root),
        terms(&ROOT_MODULE_FILTER),
        "{}",
        stderr_of(&root)
    );
    assert_eq!(
        filter_terms(&member),
        terms(&ALPHA_MODULE_FILTER),
        "{}",
        stderr_of(&member)
    );
}

#[test]
fn a_workspace_with_exclude_selects_the_root_tests_and_no_test_of_the_excluded_crate() {
    let mut files =
        root_files("[workspace]\nmembers = [\"crates/alpha\"]\nexclude = [\"tools/standalone\"]\n");
    files.extend(package_files("alpha", "crates/alpha/", "inner", ""));
    files.extend(package_files(
        "standalone",
        "tools/standalone/",
        "helper",
        "\n[workspace]\n",
    ));

    let root = run_with_fake_cargo(&files, "src/dep.rs");
    let excluded = run_with_fake_cargo(&files, "tools/standalone/src/helper.rs");

    assert_eq!(
        filter_terms(&root),
        terms(&[
            "package(rootpkg) & binary(rootpkg_it)",
            "package(rootpkg) & test(/^dep::/)",
        ]),
        "{}",
        stderr_of(&root)
    );
    assert_eq!(stdout_of(&excluded), "", "{}", stderr_of(&excluded));
    assert!(
        stderr_of(&excluded).contains("0 affected"),
        "{}",
        stderr_of(&excluded)
    );
}

#[test]
fn a_virtual_workspace_selects_only_inside_the_members() {
    let mut files = vec![(
        "Cargo.toml".to_string(),
        "[workspace]\nmembers = [\"crates/alpha\"]\n".to_string(),
    )];
    files.extend(package_files("alpha", "crates/alpha/", "inner", ""));

    let output = run_with_fake_cargo(&files, "crates/alpha/src/inner.rs");

    assert_eq!(
        filter_terms(&output),
        terms(&ALPHA_MODULE_FILTER),
        "{}",
        stderr_of(&output)
    );
}
