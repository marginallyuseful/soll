#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

const UNIT_TESTS: &str = "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";

type Files = Vec<(String, String)>;

fn manifest(name: &str, extra: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}")
}

fn package(name: &str, dir: &str, module: &str, extra: &str) -> Files {
    vec![
        (format!("{dir}Cargo.toml"), manifest(name, extra)),
        (
            format!("{dir}src/lib.rs"),
            format!("pub mod {module};\n\npub fn run() {{}}\n"),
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

fn with_root_manifest(mut files: Files, root_manifest: &str) -> Files {
    files.insert(0, ("Cargo.toml".to_string(), root_manifest.to_string()));
    files
}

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

fn nextest_list_accepts(root: &Path, expression: &str) {
    for flags in [&[][..], &["--workspace"][..]] {
        let output = Command::new("cargo")
            .args(["nextest", "list", "--offline"])
            .args(flags)
            .args(["-E", expression])
            .env("CARGO_TARGET_DIR", root.join("target"))
            .current_dir(root)
            .output()
            .expect("spawn cargo nextest list");
        assert!(
            output.status.success(),
            "cargo nextest list {} -E '{expression}' failed:\n{}",
            flags.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
        eprintln!(
            "nextest accepted {} -E '{expression}':\n{}",
            flags.join(" "),
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

fn run(files: &[(String, String)], changed: &str) -> Output {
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

    let output = Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"))
        .args(["--changed", changed])
        .env("PATH", path)
        .current_dir(root)
        .output()
        .expect("spawn cargo-nextest-soll");

    if std::env::var_os("SOLL_REAL_NEXTEST").is_some() && root.join("Cargo.toml").is_file() {
        if let Some(expression) = try_expression(&output) {
            nextest_list_accepts(root, &expression);
        }
    }
    output
}

fn try_expression(output: &Output) -> Option<String> {
    let line = String::from_utf8_lossy(&output.stdout);
    line.trim()
        .split(" -E ")
        .nth(1)
        .map(|expression| expression.to_string())
}

fn expression(output: &Output) -> String {
    try_expression(output).unwrap_or_else(|| {
        panic!(
            "no filter in {:?}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn assert_no_run(output: &Output) {
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("0 affected"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn an_excluded_package_does_not_join_the_filter_of_a_root_change() {
    let mut files = with_root_manifest(
        package("root", "", "dep", ""),
        &manifest("root", "\n[workspace]\nexclude = [\"tools/t\"]\n"),
    );
    files.push(("tools/t/Cargo.toml".to_string(), manifest("t", "")));
    files.push((
        "tools/t/src/lib.rs".to_string(),
        format!("use crate::dep;\n{UNIT_TESTS}"),
    ));
    files.retain(|(path, _)| path != "tests/root_it.rs");

    let output = run(&files, "src/dep.rs");

    assert_eq!(
        expression(&output),
        "package(root) & test(/^dep::/)",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_standalone_crate_below_the_root_does_not_join_the_filter_of_a_root_change() {
    let mut files = package("root", "", "dep", "");
    files.retain(|(path, _)| path != "tests/root_it.rs");
    files.push((
        "ex/demo/Cargo.toml".to_string(),
        manifest("demo", "\n[dependencies]\nroot = { path = \"../..\" }\n"),
    ));
    files.push(("ex/demo/src/lib.rs".to_string(), String::new()));
    files.push((
        "ex/demo/tests/t.rs".to_string(),
        "use root::dep;\n\n#[test]\nfn runs() {\n    dep::value();\n}\n".to_string(),
    ));

    let output = run(&files, "src/dep.rs");

    assert_eq!(
        expression(&output),
        "package(root) & test(/^dep::/)",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_standalone_crate_below_a_member_does_not_join_the_filter_of_a_member_change() {
    let mut files = with_root_manifest(
        package("alpha", "crates/alpha/", "inner", ""),
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/alpha\"]\n",
    );
    files.push((
        "crates/alpha/tools/s/Cargo.toml".to_string(),
        manifest(
            "s",
            "\n[dependencies]\nalpha = { path = \"../..\" }\n\n[workspace]\n",
        ),
    ));
    files.push(("crates/alpha/tools/s/src/lib.rs".to_string(), String::new()));
    files.push((
        "crates/alpha/tools/s/tests/s_it.rs".to_string(),
        "use alpha::inner;\n\n#[test]\nfn runs() {\n    inner::value();\n}\n".to_string(),
    ));

    let output = run(&files, "crates/alpha/src/inner.rs");

    assert_eq!(
        expression(&output),
        "package(alpha) & binary(alpha_it) | package(alpha) & test(/^inner::/)",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_fuzz_package_does_not_join_the_filter_of_a_root_change() {
    let mut files = package("root", "", "dep", "");
    files.retain(|(path, _)| path != "tests/root_it.rs");
    files.push((
        "fuzz/Cargo.toml".to_string(),
        manifest(
            "root-fuzz",
            "\n[dependencies]\nroot = { path = \"..\" }\n\n[workspace]\n",
        ),
    ));
    files.push((
        "fuzz/src/lib.rs".to_string(),
        format!("use root::dep;\n{UNIT_TESTS}"),
    ));
    files.push((
        "fuzz/tests/f.rs".to_string(),
        "use root::dep;\n\n#[test]\nfn runs() {\n    dep::value();\n}\n".to_string(),
    ));

    let output = run(&files, "src/dep.rs");

    assert_eq!(
        expression(&output),
        "package(root) & test(/^dep::/)",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_change_inside_a_package_outside_a_virtual_workspace_selects_no_test() {
    let mut files = with_root_manifest(
        package("alpha", "crates/alpha/", "inner", ""),
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/alpha\"]\n",
    );
    files.extend(package(
        "standalone",
        "tools/standalone/",
        "helper",
        "\n[workspace]\n",
    ));

    let output = run(&files, "tools/standalone/src/helper.rs");

    assert_no_run(&output);
}

#[test]
fn a_package_excluded_from_a_glob_member_list_gets_no_filter() {
    let mut files = with_root_manifest(
        package("alpha", "crates/alpha/", "inner", ""),
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/*\"]\nexclude = [\"crates/skip\"]\n",
    );
    files.extend(package("skip", "crates/skip/", "helper", ""));

    let skipped = run(&files, "crates/skip/src/helper.rs");
    let member = run(&files, "crates/alpha/src/inner.rs");

    assert_no_run(&skipped);
    assert_eq!(
        expression(&member),
        "package(alpha) & binary(alpha_it) | package(alpha) & test(/^inner::/)",
        "{}",
        String::from_utf8_lossy(&member.stderr)
    );
}

#[test]
fn a_path_dependency_of_a_member_below_the_root_stays_in_the_filter() {
    let mut files = with_root_manifest(
        package(
            "alpha",
            "crates/alpha/",
            "inner",
            "\n[dependencies]\nutil = { path = \"../util\" }\n",
        ),
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/alpha\"]\n",
    );
    files.extend(package("util", "crates/util/", "helper", ""));
    files.retain(|(path, _)| path != "crates/util/tests/util_it.rs");

    let output = run(&files, "crates/util/src/helper.rs");

    assert_eq!(
        expression(&output),
        "package(util) & test(/^helper::/)",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_repository_without_a_root_manifest_gets_the_filter_of_a_root_workspace_of_the_same_package() {
    let files = package("alpha", "crates/alpha/", "inner", "");
    let in_workspace = with_root_manifest(
        files.clone(),
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/alpha\"]\n",
    );

    let output = run(&files, "crates/alpha/src/inner.rs");
    let workspace_output = run(&in_workspace, "crates/alpha/src/inner.rs");

    assert_eq!(
        expression(&output),
        "package(alpha) & binary(alpha_it) | package(alpha) & test(/^inner::/)",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(expression(&output), expression(&workspace_output));
}

fn flat_package(name: &str, dir: &str) -> Files {
    vec![
        (
            format!("{dir}Cargo.toml"),
            manifest(
                name,
                "\n[lib]\npath = \"lib.rs\"\n\n[[test]]\nname = \"it\"\npath = \"it.rs\"\n",
            ),
        ),
        (format!("{dir}lib.rs"), UNIT_TESTS.trim_start().to_string()),
        (format!("{dir}it.rs"), "#[test]\nfn runs() {}\n".to_string()),
    ]
}

#[test]
fn a_package_below_another_package_under_a_double_star_member_pattern_gets_a_filter() {
    let mut files = with_root_manifest(
        flat_package("group", "crates/group/"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/**\"]\n",
    );
    files.extend(flat_package("deep", "crates/group/deep/"));

    let output = run(&files, "crates/group/deep/it.rs");

    assert_eq!(
        expression(&output),
        "package(deep) & binary(it)",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
