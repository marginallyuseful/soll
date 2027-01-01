#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

const LIB: &str = "pub fn value() -> u32 {\n    1\n}\n";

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

fn test_reading(expression: &str) -> String {
    format!("#[test]\nfn it_reads() {{\n    let path = {expression};\n    assert!(std::path::Path::new(&path).exists());\n}}\n")
}

fn workspace(files: &[(&str, &str)]) -> TempDir {
    let workspace = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = workspace.path();
    write(
        &root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
    );
    for name in ["alpha", "beta"] {
        write(
            &root.join(format!("crates/{name}/Cargo.toml")),
            &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
        );
        write(&root.join(format!("crates/{name}/src/lib.rs")), LIB);
    }
    write(&root.join("deploy/app.yaml"), "replicas: 1\n");
    write(&root.join("deploy/nested/other.yaml"), "replicas: 1\n");
    write(&root.join("notes/readme.md"), "text\n");
    for (path, content) in files {
        write(&root.join(path), content);
    }
    git(root, &["init", "-q", "-b", "main"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "base"]);
    workspace
}

fn filter(root: &Path, changed: &str) -> String {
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
    command.env("PATH", path).current_dir(root);
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    let output = command
        .args(["--changed", changed])
        .output()
        .expect("spawn cargo-nextest-soll");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

const READER: &str = "package(alpha) & binary(reads)";

fn assert_reader(expression: &str, changed: &str, selected: bool) {
    let workspace = workspace(&[("crates/alpha/tests/reads.rs", &test_reading(expression))]);
    let found = filter(workspace.path(), changed);
    assert_eq!(
        found.contains(READER),
        selected,
        "{expression}, change of {changed}: {found}"
    );
}

#[test]
fn a_file_that_a_test_reads_at_run_time_selects_the_test() {
    let concat = "concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../deploy/app.yaml\")";
    assert_reader(concat, "deploy/app.yaml", true);
    assert_reader(concat, "deploy/nested/other.yaml", false);
}

#[test]
fn a_directory_that_a_test_reads_selects_the_test_for_each_file_below_it() {
    let join = "std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../deploy\")";
    assert_reader(join, "deploy/app.yaml", true);
    assert_reader(join, "deploy/nested/other.yaml", true);
    assert_reader(join, "notes/readme.md", false);
}

#[test]
fn a_new_file_in_a_directory_that_a_test_reads_selects_the_test() {
    let join = "std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../deploy\")";
    let workspace = workspace(&[("crates/alpha/tests/reads.rs", &test_reading(join))]);
    write(&workspace.path().join("deploy/new.yaml"), "replicas: 2\n");
    let found = filter(workspace.path(), "deploy/new.yaml");
    assert!(found.contains(READER), "{found}");
}

#[test]
fn a_deleted_file_of_a_directory_that_a_test_reads_selects_the_test() {
    let join = "std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"../../deploy\")";
    let workspace = workspace(&[("crates/alpha/tests/reads.rs", &test_reading(join))]);
    std::fs::remove_file(workspace.path().join("deploy/nested/other.yaml")).expect("delete");
    let found = filter(workspace.path(), "deploy/nested/other.yaml");
    assert!(found.contains(READER), "{found}");
}

#[test]
fn a_test_that_scans_the_sources_of_its_package_runs_for_each_source_change() {
    let workspace = workspace(&[
        ("crates/alpha/src/lib.rs", "pub mod unused;\n"),
        ("crates/alpha/src/unused.rs", LIB),
        (
            "crates/alpha/tests/reads.rs",
            &test_reading("std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(\"src\")"),
        ),
    ]);
    let found = filter(workspace.path(), "crates/alpha/src/unused.rs");
    assert!(found.contains(READER), "{found}");
    let found = filter(workspace.path(), "crates/beta/src/lib.rs");
    assert!(!found.contains(READER), "{found}");
}

#[test]
fn a_test_with_an_open_path_below_its_package_runs_for_each_change_of_the_package() {
    let open =
        "std::path::Path::new(env!(\"CARGO_MANIFEST_DIR\")).join(std::env::var(\"X\").unwrap())";
    let workspace = workspace(&[
        ("crates/alpha/style.css", "a {}\n"),
        ("crates/alpha/tests/reads.rs", &test_reading(open)),
    ]);
    let found = filter(workspace.path(), "crates/alpha/style.css");
    assert!(found.contains(READER), "{found}");
    let found = filter(workspace.path(), "deploy/app.yaml");
    assert!(!found.contains(READER), "{found}");
}

#[test]
fn a_source_file_does_not_depend_on_the_directory_that_holds_it() {
    let workspace = workspace(&[
        (
            "crates/alpha/src/lib.rs",
            "pub fn root() -> &'static str {\n    env!(\"CARGO_MANIFEST_DIR\")\n}\n",
        ),
        ("crates/alpha/style.css", "a {}\n"),
        (
            "crates/alpha/tests/uses.rs",
            "#[test]\nfn t() {\n    assert!(!alpha::root().is_empty());\n}\n",
        ),
    ]);
    let found = filter(workspace.path(), "crates/alpha/style.css");
    assert!(!found.contains("package(alpha)"), "{found}");
}

#[test]
fn a_change_of_a_binary_target_selects_the_tests_of_that_binary() {
    let unit = "fn main() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {}\n}\n";
    let workspace = workspace(&[
        ("crates/alpha/src/bin/fake-tool.rs", unit),
        (
            "crates/alpha/src/bin/multi/main.rs",
            "mod part;\nfn main() {}\n",
        ),
        ("crates/alpha/src/bin/multi/part.rs", unit),
    ]);
    let found = filter(workspace.path(), "crates/alpha/src/bin/fake-tool.rs");
    assert!(
        found.contains("package(alpha) & binary(fake-tool)"),
        "{found}"
    );
    let found = filter(workspace.path(), "crates/alpha/src/bin/multi/part.rs");
    assert!(!found.contains("test(/^bin::"), "{found}");
    assert!(found.contains("package(alpha)"), "{found}");
}

#[test]
fn a_test_that_builds_a_package_with_cargo_runs_for_a_change_of_that_package() {
    let workspace = workspace(&[
        ("crates/beta/src/lib.rs", "pub mod used;\npub mod unused;\n"),
        ("crates/beta/src/used.rs", LIB),
        ("crates/beta/src/unused.rs", LIB),
        (
            "crates/beta/src/main.rs",
            "fn main() {\n    beta::used::value();\n}\n",
        ),
        (
            "crates/alpha/tests/reads.rs",
            "#[test]\nfn t() {\n    std::process::Command::new(\"cargo\").args([\"build\", \"-p\", \"beta\"]).status().unwrap();\n}\n",
        ),
    ]);
    for changed in ["crates/beta/src/main.rs", "crates/beta/src/used.rs"] {
        let found = filter(workspace.path(), changed);
        assert!(found.contains(READER), "{changed}: {found}");
    }
    let found = filter(workspace.path(), "notes/readme.md");
    assert!(!found.contains(READER), "{found}");
}

#[test]
fn a_test_that_gets_a_binary_name_from_a_list_runs_for_a_change_of_each_binary() {
    let workspace = workspace(&[
        ("crates/alpha/src/bin/first.rs", "fn main() {}\n"),
        ("crates/alpha/src/bin/second.rs", "fn main() {}\n"),
        (
            "crates/beta/tests/builds.rs",
            "#[test]\nfn it_builds() {\n    for name in [\"first\", \"second\"] {\n        std::process::Command::new(\"cargo\").args([\"run\", \"--bin\", name]);\n    }\n}\n",
        ),
    ]);
    for name in ["first", "second"] {
        let filter = filter(workspace.path(), &format!("crates/alpha/src/bin/{name}.rs"));
        assert!(
            filter.contains("package(beta) & binary(builds)"),
            "{name}: {filter}"
        );
    }
}

#[test]
fn a_file_below_a_constant_root_selects_the_test_that_joins_the_path_later() {
    let workspace = workspace(&[(
        "crates/alpha/tests/reads.rs",
        "const ROOT: &str = env!(\"CARGO_MANIFEST_DIR\");\n#[test]\nfn it_reads() {\n    std::fs::read(format!(\"{ROOT}/../../deploy/app.yaml\")).unwrap();\n}\n",
    )]);
    let selected = filter(workspace.path(), "deploy/app.yaml");
    assert!(
        selected.contains("package(alpha) & binary(reads)"),
        "{selected}"
    );
    let other = filter(workspace.path(), "deploy/nested/other.yaml");
    assert!(!other.contains("binary(reads)"), "{other}");
}

#[test]
fn a_module_with_a_path_attribute_runs_under_the_name_of_its_declaration() {
    const UNIT: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";
    let workspace = workspace(&[
        (
            "crates/alpha/src/lib.rs",
            "#[path = \"platform/unix.rs\"]\nmod sys;\n#[path = \"plain.rs\"]\nmod plain;\n",
        ),
        (
            "crates/alpha/src/platform/unix.rs",
            &format!("mod child;\n{UNIT}"),
        ),
        ("crates/alpha/src/platform/child.rs", UNIT),
        ("crates/alpha/src/plain.rs", UNIT),
    ]);
    for name in ["unix", "child"] {
        let renamed = filter(
            workspace.path(),
            &format!("crates/alpha/src/platform/{name}.rs"),
        );
        assert!(renamed.contains("package(alpha)"), "{renamed}");
        assert!(!renamed.contains("platform::"), "{renamed}");
    }
    let same_name = filter(workspace.path(), "crates/alpha/src/plain.rs");
    assert!(same_name.contains("test(/^plain::/)"), "{same_name}");
}
