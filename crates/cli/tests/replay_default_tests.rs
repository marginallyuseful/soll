use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

const WARNING_KEY: &str = "resolve.tsconfig-paths";

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn run_soll_raw(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary")
}

fn json_of(output: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn run_soll(root: &Path, args: &[&str]) -> Value {
    json_of(&run_soll_raw(root, args))
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn repo(soll_toml: Option<&str>) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    write_file(
        root,
        "package.json",
        r#"{"name":"demo","private":true,"workspaces":["packages/*"]}"#,
    );
    write_file(
        root,
        "tsconfig.json",
        r#"{"compilerOptions":{"baseUrl":".","paths":{"@app/*":["src/*"]}}}"#,
    );
    write_file(
        root,
        "packages/lib/package.json",
        r#"{"name":"@demo/lib","main":"./src/index.ts"}"#,
    );
    write_file(root, "packages/lib/src/index.ts", "export const lib = 1;\n");
    write_file(root, "src/util.ts", "export const util = 2;\n");
    write_file(root, "src/local.ts", "export const local = 3;\n");
    write_file(
        root,
        "src/main.ts",
        "import { util } from \"@app/util\";\nimport { local } from \"./local\";\nimport { lib } from \"@demo/lib\";\nexport const main = [util, local, lib];\n",
    );
    if let Some(content) = soll_toml {
        write_file(root, "soll.toml", content);
    }
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn edge_target(inspect: &Value, specifier: &str) -> (String, String) {
    let edges: Vec<&Value> = inspect["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|e| e["rawSpecifier"] == specifier)
        .collect();
    assert_eq!(edges.len(), 1, "{specifier}: {inspect:#}");
    (
        edges[0]["kind"].as_str().unwrap_or_default().to_owned(),
        edges[0]["to"].as_str().unwrap_or_default().to_owned(),
    )
}

fn assert_replay_resolves_each_import(inspect: &Value) {
    assert_eq!(
        edge_target(inspect, "@app/util"),
        ("Resolved".to_owned(), "src/util.ts".to_owned()),
        "{inspect:#}"
    );
    assert_eq!(
        edge_target(inspect, "./local"),
        ("Resolved".to_owned(), "src/local.ts".to_owned()),
        "{inspect:#}"
    );
    assert_eq!(
        edge_target(inspect, "@demo/lib"),
        (
            "Resolved".to_owned(),
            "packages/lib/src/index.ts".to_owned()
        ),
        "{inspect:#}"
    );
}

fn warning_count(output: &Output) -> usize {
    stderr_of(output).matches(WARNING_KEY).count()
}

#[test]
fn default_config_resolves_a_tsconfig_paths_alias() {
    let dir = repo(None);

    let inspect = run_soll(dir.path(), &["inspect", "src/main.ts"]);

    assert_replay_resolves_each_import(&inspect);
}

#[test]
fn default_config_selects_the_importer_of_an_aliased_file() {
    let dir = repo(None);

    let affected = run_soll(dir.path(), &["affected", "--changed", "src/util.ts"]);

    let mut paths: Vec<&str> = affected["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|f| f["path"].as_str().expect("path"))
        .collect();
    paths.sort_unstable();
    assert_eq!(paths, vec!["src/main.ts", "src/util.ts"], "{affected:#}");
}

#[test]
fn tsconfig_paths_false_still_resolves_every_import_through_the_replay() {
    let dir = repo(Some("[resolve]\ntsconfig-paths = false\n"));

    let inspect = run_soll(dir.path(), &["inspect", "src/main.ts"]);

    assert_replay_resolves_each_import(&inspect);
}

#[test]
fn replay_resolves_when_each_other_resolve_provision_is_off() {
    let dir = repo(Some(
        "[resolve]\nfile-relative = false\nworkspaces = false\npackage-manager = false\npackage-imports = false\n",
    ));

    let inspect = run_soll(dir.path(), &["inspect", "src/main.ts"]);

    assert_replay_resolves_each_import(&inspect);
}

#[test]
fn core_only_flag_still_resolves_every_import_through_the_replay() {
    let dir = repo(None);

    let inspect = run_soll(dir.path(), &["inspect", "src/main.ts", "--core-only"]);

    assert_replay_resolves_each_import(&inspect);
}

#[test]
fn tsconfig_paths_false_prints_the_warning_once_on_stderr() {
    let dir = repo(Some("[resolve]\ntsconfig-paths = false\n"));

    let output = run_soll_raw(dir.path(), &["affected", "--changed", "src/util.ts"]);

    let stderr = stderr_of(&output);
    assert_eq!(warning_count(&output), 1, "{stderr}");
    assert!(stderr.contains("no effect"), "{stderr}");
}

#[test]
fn tsconfig_paths_true_prints_the_warning_once_on_stderr() {
    let dir = repo(Some("[resolve]\ntsconfig-paths = true\n"));

    let output = run_soll_raw(dir.path(), &["inspect", "src/main.ts"]);

    assert_eq!(warning_count(&output), 1, "{}", stderr_of(&output));
}

#[test]
fn provision_flag_for_tsconfig_paths_prints_the_warning_once_on_stderr() {
    let dir = repo(None);

    let output = run_soll_raw(
        dir.path(),
        &["inspect", "src/main.ts", "--provision", "tsconfig-paths"],
    );

    assert_eq!(warning_count(&output), 1, "{}", stderr_of(&output));
}

#[test]
fn key_in_soll_toml_and_provision_flag_print_the_warning_once() {
    let dir = repo(Some("[resolve]\ntsconfig-paths = true\n"));

    let output = run_soll_raw(
        dir.path(),
        &["inspect", "src/main.ts", "--provision", "tsconfig-paths"],
    );

    assert_eq!(warning_count(&output), 1, "{}", stderr_of(&output));
}

#[test]
fn provision_flag_and_enable_flag_for_tsconfig_paths_print_the_warning_once() {
    let dir = repo(None);

    let output = run_soll_raw(
        dir.path(),
        &[
            "affected",
            "--changed",
            "src/util.ts",
            "--provision",
            "tsconfig-paths",
            "--enable",
            "tsconfig-paths",
        ],
    );

    assert_eq!(warning_count(&output), 1, "{}", stderr_of(&output));
}

#[test]
fn config_without_tsconfig_paths_prints_no_warning() {
    let with_toml = repo(Some("[resolve]\nworkspaces = true\n"));
    let without_toml = repo(None);

    for dir in [&with_toml, &without_toml] {
        let output = run_soll_raw(dir.path(), &["inspect", "src/main.ts"]);
        assert_eq!(warning_count(&output), 0, "{}", stderr_of(&output));
    }
}

#[test]
fn each_run_prints_the_warning_once() {
    let dir = repo(Some("[resolve]\ntsconfig-paths = false\n"));
    let first = run_soll_raw(dir.path(), &["inspect", "src/main.ts"]);
    let second = run_soll_raw(dir.path(), &["inspect", "src/main.ts"]);

    assert_eq!(warning_count(&first), 1, "{}", stderr_of(&first));
    assert_eq!(warning_count(&second), 1, "{}", stderr_of(&second));
}

#[test]
fn config_output_has_no_tsconfig_paths_key() {
    for soll_toml in [
        None,
        Some("[resolve]\ntsconfig-paths = true\n"),
        Some("[resolve]\ntsconfig-paths = false\n"),
        Some("[resolve]\ntsconfig-paths = \"yes\"\n"),
    ] {
        let dir = repo(soll_toml);
        let config = run_soll(dir.path(), &["config"]);
        let resolve = config["data"]["resolve"]
            .as_object()
            .unwrap_or_else(|| panic!("{config:#}"));

        assert!(!resolve.contains_key("tsconfigPaths"), "{config:#}");
        assert!(resolve.contains_key("fileRelative"), "{config:#}");
    }
}

#[test]
fn config_loads_any_value_of_the_key_and_prints_the_warning_once() {
    for value in ["true", "false", "\"yes\"", "3", "[1, 2]", "{ a = 1 }"] {
        let dir = repo(Some(&format!("[resolve]\ntsconfig-paths = {value}\n")));

        let output = run_soll_raw(dir.path(), &["config"]);

        let config = json_of(&output);
        assert_eq!(config["ok"], true, "{value}: {config:#}");
        assert_eq!(warning_count(&output), 1, "{value}: {}", stderr_of(&output));
    }
}
