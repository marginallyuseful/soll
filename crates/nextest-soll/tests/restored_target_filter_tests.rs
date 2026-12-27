#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("directory");
    std::fs::write(path, content).expect("file");
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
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

fn workspace() -> TempDir {
    let workspace = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = workspace.path();
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
    );
    for name in ["alpha", "beta", "gamma"] {
        write(
            &root.join(format!("crates/{name}/Cargo.toml")),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        );
        write(
            &root.join(format!("crates/{name}/src/lib.rs")),
            "pub fn value() -> u32 {\n    1\n}\n",
        );
        write(
            &root.join(format!("crates/{name}/tests/it.rs")),
            &format!("use {name}::value;\n\n#[test]\nfn it_works() {{\n    assert_eq!(value(), 1);\n}}\n"),
        );
    }
    write(
        &root.join("crates/delta/Cargo.toml"),
        "[package]\nname = \"delta\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\ngamma = { path = \"../gamma\" }\n",
    );
    write(
        &root.join("crates/delta/src/lib.rs"),
        "pub fn value() -> u32 {\n    gamma::value()\n}\n",
    );
    write(
        &root.join("crates/delta/tests/it.rs"),
        "#[test]\nfn it_works() {\n    assert_eq!(delta::value(), 1);\n}\n",
    );
    write(
        &root.join("crates/alpha/tests/gone.rs"),
        "#[test]\nfn gone_works() {\n    assert_eq!(alpha::value(), 1);\n}\n",
    );
    write(
        &root.join("crates/alpha/tests/big/main.rs"),
        "#[test]\nfn big_works() {\n    assert_eq!(alpha::value(), 1);\n}\n",
    );
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "base"]);
    workspace
}

fn run(workspace: &Path, args: &[&str]) -> Output {
    let bin = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let fake_cargo = bin.path().join("cargo");
    write(&fake_cargo, "#!/bin/sh\necho \"fake-cargo $*\"\n");
    std::fs::set_permissions(&fake_cargo, std::fs::Permissions::from_mode(0o755))
        .expect("executable");
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"));
    command.env("PATH", path).current_dir(workspace);
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    command.args(args);
    command.output().expect("spawn cargo-nextest-soll")
}

fn package_dirs(root: &Path) -> Vec<(String, PathBuf)> {
    let mut packages = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).expect("crates") {
        let dir = entry.expect("entry").path();
        if let Ok(manifest) = std::fs::read_to_string(dir.join("Cargo.toml")) {
            let name = manifest
                .lines()
                .find_map(|line| line.strip_prefix("name = \""))
                .and_then(|rest| rest.strip_suffix('"'))
                .expect("a package name");
            packages.push((name.to_owned(), dir));
        }
    }
    packages
}

fn term_argument<'a>(term: &'a str, name: &str) -> Option<&'a str> {
    term.strip_prefix(name)?
        .strip_prefix('(')?
        .strip_suffix(')')
}

fn filter_of(output: &Output) -> Option<String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().find(|line| line.starts_with("fake-cargo"))?;
    let (_, filter) = line.split_once(" -E ")?;
    Some(filter.to_owned())
}

fn assert_every_fragment_names_an_existing_target(root: &Path, output: &Output) -> Vec<String> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let Some(filter) = filter_of(output) else {
        return Vec::new();
    };
    let packages = package_dirs(root);
    let fragments: Vec<String> = filter.split(" | ").map(str::to_owned).collect();
    for fragment in &fragments {
        let terms: Vec<&str> = fragment.split(" & ").collect();
        let package = terms
            .iter()
            .find_map(|term| term_argument(term, "package"))
            .unwrap_or_else(|| panic!("no package in `{fragment}`"));
        let dir = packages
            .iter()
            .find(|(name, _)| name == package)
            .map(|(_, dir)| dir)
            .unwrap_or_else(|| panic!("package `{package}` does not exist: {filter}"));
        if let Some(binary) = terms.iter().find_map(|term| term_argument(term, "binary")) {
            let exists = dir.join(format!("tests/{binary}.rs")).is_file()
                || dir.join(format!("tests/{binary}/main.rs")).is_file();
            assert!(exists, "binary `{binary}` does not exist: {filter}");
        }
    }
    fragments
}

fn mentions(fragments: &[String], term: &str) -> bool {
    fragments.iter().any(|fragment| fragment.contains(term))
}

fn remove(root: &Path, path: &str) {
    std::fs::remove_file(root.join(path)).expect("deleted");
}

#[test]
fn a_deleted_test_file_puts_no_missing_binary_in_the_filter() {
    let workspace = workspace();
    let root = workspace.path();
    remove(root, "crates/alpha/tests/gone.rs");

    let output = run(root, &[]);

    let fragments = assert_every_fragment_names_an_existing_target(root, &output);
    assert!(!mentions(&fragments, "binary(gone)"), "{fragments:?}");
}

#[test]
fn an_unstaged_rename_of_a_test_file_keeps_only_the_new_binary() {
    let workspace = workspace();
    let root = workspace.path();
    std::fs::rename(
        root.join("crates/alpha/tests/gone.rs"),
        root.join("crates/alpha/tests/gone2.rs"),
    )
    .expect("renamed");

    let output = run(root, &[]);

    let fragments = assert_every_fragment_names_an_existing_target(root, &output);
    assert!(mentions(&fragments, "binary(gone2)"), "{fragments:?}");
    assert!(!mentions(&fragments, "binary(gone)"), "{fragments:?}");
}

#[test]
fn a_staged_rename_of_a_test_file_keeps_only_the_new_binary() {
    let workspace = workspace();
    let root = workspace.path();
    git(
        root,
        &[
            "mv",
            "crates/alpha/tests/gone.rs",
            "crates/alpha/tests/gone2.rs",
        ],
    );

    let output = run(root, &[]);

    let fragments = assert_every_fragment_names_an_existing_target(root, &output);
    assert!(mentions(&fragments, "binary(gone2)"), "{fragments:?}");
    assert!(!mentions(&fragments, "binary(gone)"), "{fragments:?}");
}

#[test]
fn a_committed_rename_of_a_test_file_with_base_keeps_only_the_new_binary() {
    let workspace = workspace();
    let root = workspace.path();
    git(
        root,
        &[
            "mv",
            "crates/alpha/tests/gone.rs",
            "crates/alpha/tests/gone2.rs",
        ],
    );
    git(root, &["commit", "-qm", "rename"]);

    let output = run(root, &["--base", "HEAD~1"]);

    let fragments = assert_every_fragment_names_an_existing_target(root, &output);
    assert!(mentions(&fragments, "binary(gone2)"), "{fragments:?}");
    assert!(!mentions(&fragments, "binary(gone)"), "{fragments:?}");
}

#[test]
fn a_deleted_test_file_keeps_the_fragments_of_another_crate() {
    let workspace = workspace();
    let root = workspace.path();
    remove(root, "crates/alpha/tests/gone.rs");
    write(
        &root.join("crates/gamma/src/lib.rs"),
        "pub fn value() -> u32 {\n    1 + 0\n}\n",
    );

    let output = run(root, &[]);

    let fragments = assert_every_fragment_names_an_existing_target(root, &output);
    assert!(mentions(&fragments, "package(gamma)"), "{fragments:?}");
    assert!(mentions(&fragments, "package(delta)"), "{fragments:?}");
    assert!(!mentions(&fragments, "binary(gone)"), "{fragments:?}");
}

#[test]
fn a_deleted_test_target_folder_puts_no_missing_binary_in_the_filter() {
    let workspace = workspace();
    let root = workspace.path();
    remove(root, "crates/alpha/tests/big/main.rs");

    let output = run(root, &[]);

    let fragments = assert_every_fragment_names_an_existing_target(root, &output);
    assert!(!mentions(&fragments, "binary(big)"), "{fragments:?}");
}

#[test]
fn a_changed_path_that_never_existed_puts_nothing_in_the_filter() {
    let workspace = workspace();
    let root = workspace.path();

    let output = run(root, &["--changed", "crates/alpha/tests/never.rs"]);

    let fragments = assert_every_fragment_names_an_existing_target(root, &output);
    assert!(fragments.is_empty(), "{fragments:?}");
}

#[test]
fn a_test_file_added_on_a_branch_and_removed_again_puts_nothing_in_the_filter() {
    let workspace = workspace();
    let root = workspace.path();
    git(root, &["checkout", "-qb", "feature"]);
    write(
        &root.join("crates/alpha/tests/added.rs"),
        "#[test]\nfn added_works() {\n    assert_eq!(alpha::value(), 1);\n}\n",
    );
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "add a test"]);
    remove(root, "crates/alpha/tests/added.rs");

    for args in [&[][..], &["--base", "main"][..]] {
        let output = run(root, args);
        let fragments = assert_every_fragment_names_an_existing_target(root, &output);
        assert!(!mentions(&fragments, "binary(added)"), "{fragments:?}");
    }
}

#[test]
fn a_removed_glob_member_puts_no_missing_package_in_the_filter() {
    let workspace = workspace();
    let root = workspace.path();
    std::fs::remove_dir_all(root.join("crates/beta")).expect("removed");

    let output = run(root, &[]);

    let fragments = assert_every_fragment_names_an_existing_target(root, &output);
    assert!(!mentions(&fragments, "package(beta)"), "{fragments:?}");
}

#[test]
fn a_deleted_source_file_still_selects_its_package() {
    let workspace = workspace();
    let root = workspace.path();
    remove(root, "crates/alpha/src/lib.rs");

    let output = run(root, &[]);

    let fragments = assert_every_fragment_names_an_existing_target(root, &output);
    assert!(mentions(&fragments, "package(alpha)"), "{fragments:?}");
    assert!(!mentions(&fragments, "package(beta)"), "{fragments:?}");
}
