use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const APP_LIB: &str = "app/crates/app/src/lib.rs";
const SHARED_LIB: &str = "shared/crates/shared/src/lib.rs";

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
    std::fs::write(file, content).expect("a fixture file");
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .output()
        .expect("git runs");
    assert!(output.status.success(), "git {args:?}");
}

const DEFAULT_APP_WORKSPACE: &str = "[workspace]\nmembers = [\"crates/app\"]\nresolver = \"2\"\n";
const SHARED_PATH: &str = "../../../shared/crates/shared";
const USES_SHARED: &str = "use shared::value as shared_value;\n\npub fn run() -> u32 {\n    shared_value()\n}\n\n\
     #[cfg(test)]\nmod tests {\n    #[test]\n    fn runs() {\n        assert_eq!(super::run(), 1);\n    }\n}\n";

struct AppLayout<'a> {
    workspace: &'a str,
    dependency_tables: String,
    lib: &'a str,
    extra_files: Vec<(&'a str, &'a str)>,
}

impl AppLayout<'_> {
    fn with_dependency_tables(tables: String) -> Self {
        Self {
            workspace: DEFAULT_APP_WORKSPACE,
            dependency_tables: tables,
            lib: USES_SHARED,
            extra_files: Vec::new(),
        }
    }
}

fn sibling_workspaces() -> TempDir {
    sibling_workspaces_with(&AppLayout::with_dependency_tables(format!(
        "[dependencies]\nshared = {{ path = \"{SHARED_PATH}\" }}\n"
    )))
}

fn sibling_workspaces_with(app: &AppLayout<'_>) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    write(root, "app/Cargo.toml", app.workspace);
    write(
        root,
        "app/crates/app/Cargo.toml",
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n{}",
            app.dependency_tables
        ),
    );
    write(root, APP_LIB, app.lib);
    for (path, content) in &app.extra_files {
        write(root, path, content);
    }
    write(
        root,
        "shared/Cargo.toml",
        "[workspace]\nmembers = [\"crates/shared\"]\nresolver = \"2\"\n",
    );
    write(
        root,
        "shared/crates/shared/Cargo.toml",
        "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(root, SHARED_LIB, "pub fn value() -> u32 {\n    1\n}\n");
    git(root, &["init", "-q"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "synthetic fixture"]);
    repository
}

fn soll(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn affected_files(root: &Path, changed: &str) -> Vec<String> {
    let envelope = soll(root, &["affected", "--changed", changed]);
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn a_path_dependency_into_a_sibling_workspace_selects_the_dependent() {
    let repository = sibling_workspaces();

    let files = affected_files(repository.path(), SHARED_LIB);

    assert!(files.iter().any(|file| file == APP_LIB), "{files:?}");
}

#[test]
fn a_use_of_a_sibling_workspace_crate_resolves_to_its_source() {
    let repository = sibling_workspaces();

    let envelope = soll(repository.path(), &["inspect", APP_LIB]);
    let targets: Vec<&str> = envelope["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["from"] == APP_LIB && edge["kind"] == "Resolved")
        .filter_map(|edge| edge["to"].as_str())
        .collect();

    assert_eq!(targets, vec![SHARED_LIB]);
}

#[test]
fn a_change_in_the_sibling_workspace_selects_no_unrelated_file() {
    let repository = sibling_workspaces();

    let files = affected_files(repository.path(), APP_LIB);

    assert_eq!(files, vec![APP_LIB.to_string()]);
}

fn resolved_targets(root: &Path, from: &str) -> Vec<String> {
    let envelope = soll(root, &["inspect", from]);
    let mut targets: Vec<String> = envelope["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["from"] == from && edge["kind"] == "Resolved")
        .filter_map(|edge| edge["to"].as_str().map(str::to_owned))
        .collect();
    targets.sort();
    targets
}

#[test]
fn a_target_specific_path_dependency_selects_the_dependent() {
    let repository = sibling_workspaces_with(&AppLayout::with_dependency_tables(format!(
        "[target.'cfg(unix)'.dependencies]\nshared = {{ path = \"{SHARED_PATH}\" }}\n"
    )));

    let files = affected_files(repository.path(), SHARED_LIB);

    assert!(files.iter().any(|file| file == APP_LIB), "{files:?}");
    assert_eq!(
        resolved_targets(repository.path(), APP_LIB),
        vec![SHARED_LIB]
    );
}

#[test]
fn a_target_specific_dev_dependency_selects_the_dependent() {
    let repository = sibling_workspaces_with(&AppLayout::with_dependency_tables(format!(
        "[target.'cfg(windows)'.dev-dependencies]\nshared = {{ path = \"{SHARED_PATH}\" }}\n"
    )));

    let files = affected_files(repository.path(), SHARED_LIB);

    assert!(files.iter().any(|file| file == APP_LIB), "{files:?}");
}

#[test]
fn a_build_dependency_selects_the_build_script() {
    const BUILD_RS: &str = "app/crates/app/build.rs";
    let mut app = AppLayout::with_dependency_tables(format!(
        "[build-dependencies]\nshared = {{ path = \"{SHARED_PATH}\" }}\n"
    ));
    app.lib = "pub fn run() -> u32 {\n    1\n}\n";
    app.extra_files = vec![(
        BUILD_RS,
        "use shared::value;\n\nfn main() {\n    value();\n}\n",
    )];
    let repository = sibling_workspaces_with(&app);

    let files = affected_files(repository.path(), SHARED_LIB);

    assert!(files.iter().any(|file| file == BUILD_RS), "{files:?}");
    assert_eq!(
        resolved_targets(repository.path(), BUILD_RS),
        vec![SHARED_LIB]
    );
}

#[test]
fn a_workspace_inherited_path_dependency_selects_the_dependent() {
    let mut app = AppLayout::with_dependency_tables(
        "[dependencies]\nshared = { workspace = true }\n".to_string(),
    );
    app.workspace = "[workspace]\nmembers = [\"crates/app\"]\nresolver = \"2\"\n\n\
         [workspace.dependencies]\nshared = { path = \"../shared/crates/shared\" }\n";
    let repository = sibling_workspaces_with(&app);

    let files = affected_files(repository.path(), SHARED_LIB);

    assert!(files.iter().any(|file| file == APP_LIB), "{files:?}");
    assert_eq!(
        resolved_targets(repository.path(), APP_LIB),
        vec![SHARED_LIB]
    );
}

#[test]
fn a_declared_path_dependency_keeps_its_target_when_another_table_names_the_crate() {
    let mut app = AppLayout::with_dependency_tables(format!(
        "[dependencies]\nshared = {{ path = \"{SHARED_PATH}\" }}\n\n\
         [build-dependencies]\nshared = {{ path = \"../../../other/crates/shared\" }}\n"
    ));
    app.extra_files = vec![
        (
            "other/Cargo.toml",
            "[workspace]\nmembers = [\"crates/shared\"]\n",
        ),
        (
            "other/crates/shared/Cargo.toml",
            "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        ),
        (
            "other/crates/shared/src/lib.rs",
            "pub fn value() -> u32 {\n    2\n}\n",
        ),
    ];
    let repository = sibling_workspaces_with(&app);

    assert_eq!(
        resolved_targets(repository.path(), APP_LIB),
        vec![SHARED_LIB]
    );
}

#[test]
fn a_target_table_dependency_that_a_root_workspace_resolves_keeps_its_edge() {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    write(
        root,
        "Cargo.toml",
        "[workspace]\nmembers = [\"app/crates/app\", \"shared/crates/shared\"]\nresolver = \"2\"\n",
    );
    write(
        root,
        "app/crates/app/Cargo.toml",
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
             [target.'cfg(unix)'.dependencies]\nshared = {{ path = \"{SHARED_PATH}\" }}\n"
        ),
    );
    write(root, APP_LIB, USES_SHARED);
    write(
        root,
        "shared/crates/shared/Cargo.toml",
        "[package]\nname = \"shared\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    );
    write(root, SHARED_LIB, "pub fn value() -> u32 {\n    1\n}\n");
    git(root, &["init", "-q"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "synthetic fixture"]);

    assert_eq!(resolved_targets(root, APP_LIB), vec![SHARED_LIB]);
    assert_eq!(
        affected_files(root, SHARED_LIB),
        vec![APP_LIB.to_string(), SHARED_LIB.to_string()]
    );
}
