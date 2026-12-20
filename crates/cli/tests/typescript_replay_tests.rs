use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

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

fn run_soll(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn commit_all(root: &Path) {
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
}

fn affected_paths(envelope: &Value) -> Vec<String> {
    let mut paths: Vec<String> = envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|f| f["path"].as_str().expect("path").to_string())
        .collect();
    paths.sort();
    paths
}

fn edges_with_specifier<'a>(inspect: &'a Value, specifier: &str) -> Vec<&'a Value> {
    inspect["data"]["edges"]
        .as_array()
        .expect("edges must be an array")
        .iter()
        .filter(|e| e["rawSpecifier"] == specifier)
        .collect()
}

fn assert_single_resolved_edge(inspect: &Value, specifier: &str, to: &str) {
    let edges = edges_with_specifier(inspect, specifier);
    assert_eq!(edges.len(), 1, "{specifier}: {inspect:#}");
    assert_eq!(edges[0]["kind"], "Resolved", "{specifier}: {inspect:#}");
    assert_eq!(edges[0]["to"], to, "{specifier}: {inspect:#}");
}

const LIB_PACKAGE_JSON: &str = r#"{
  "name": "@demo/lib",
  "exports": {
    ".": {
      "@demo/source": "./src/index.ts",
      "import": { "types": "./dist/index.d.ts", "default": "./dist/index.js" }
    },
    "./util": {
      "@demo/source": "./src/util.ts",
      "import": { "types": "./dist/util.d.ts", "default": "./dist/util.js" }
    }
  }
}"#;

fn source_condition_repo(base_conditions: &str) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    write_file(
        root,
        "package.json",
        r#"{"name":"demo","private":true,"workspaces":["packages/*"]}"#,
    );
    write_file(root, "soll.toml", "[resolve]\ntsconfig-paths = true\n");
    write_file(
        root,
        "tsconfig.base.json",
        &format!(
            r#"{{"compilerOptions":{{"moduleResolution":"bundler","module":"esnext"{base_conditions}}}}}"#
        ),
    );
    write_file(
        root,
        "tsconfig.json",
        r#"{"extends":"./tsconfig.base.json","compilerOptions":{"baseUrl":".","paths":{"*":["./public/*"]}}}"#,
    );
    write_file(root, "packages/lib/package.json", LIB_PACKAGE_JSON);
    write_file(
        root,
        "packages/lib/src/index.ts",
        "export const index = 1;\n",
    );
    write_file(root, "packages/lib/src/util.ts", "export const util = 2;\n");
    write_file(
        root,
        "public/app/core/helper.ts",
        "export const helper = 3;\n",
    );
    write_file(
        root,
        "public/app/main.ts",
        "import { index } from \"@demo/lib\";\nimport { util } from \"@demo/lib/util\";\nimport { helper } from \"app/core/helper\";\n",
    );
    commit_all(root);
    dir
}

#[test]
fn custom_conditions_select_the_source_export() {
    let dir = source_condition_repo(r#","customConditions":["@demo/source"]"#);
    let root = dir.path();

    let inspect = run_soll(root, &["inspect", "public/app/main.ts"]);
    assert_single_resolved_edge(&inspect, "@demo/lib", "packages/lib/src/index.ts");
    assert_single_resolved_edge(&inspect, "@demo/lib/util", "packages/lib/src/util.ts");
}

#[test]
fn grafana_like_package_selects_the_importer_when_the_source_file_changes() {
    let dir = source_condition_repo(r#","customConditions":["@demo/source"]"#);
    let root = dir.path();

    let inspect = run_soll(root, &["inspect", "public/app/main.ts"]);
    assert_single_resolved_edge(&inspect, "app/core/helper", "public/app/core/helper.ts");
    assert_single_resolved_edge(&inspect, "@demo/lib/util", "packages/lib/src/util.ts");

    let affected = run_soll(root, &["affected", "--changed", "packages/lib/src/util.ts"]);
    assert!(
        affected_paths(&affected).contains(&"public/app/main.ts".to_string()),
        "{affected:#}"
    );
}

#[test]
fn without_custom_conditions_an_unbuilt_dist_export_stays_unresolved() {
    let dir = source_condition_repo("");
    let root = dir.path();

    let inspect = run_soll(root, &["inspect", "public/app/main.ts"]);
    for specifier in ["@demo/lib", "@demo/lib/util"] {
        let edges = edges_with_specifier(&inspect, specifier);
        assert!(
            !edges.is_empty() && edges.iter().all(|e| e["kind"] == "Unresolved"),
            "{specifier}: {inspect:#}"
        );
    }
}

fn unresolved_repo(package_files: usize, importers: usize) -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    write_file(
        root,
        "package.json",
        r#"{"name":"demo","private":true,"workspaces":["packages/*"]}"#,
    );
    write_file(root, "soll.toml", "[resolve]\ntsconfig-paths = true\n");
    write_file(
        root,
        "packages/lib/package.json",
        r#"{"name":"@demo/lib","exports":{"./helper":"./src/helper.ts"}}"#,
    );
    write_file(root, "packages/lib/src/helper.ts", "export const h = 1;\n");
    for i in 0..package_files {
        write_file(
            root,
            &format!("packages/lib/src/extra{i}.ts"),
            "export const e = 1;\n",
        );
    }
    write_file(root, "packages/app/package.json", r#"{"name":"@demo/app"}"#);
    for i in 0..importers {
        write_file(
            root,
            &format!("packages/app/src/user{i}.ts"),
            "import { gone } from \"@demo/lib/gone\";\n",
        );
    }
    commit_all(root);
    dir
}

fn unresolved_edge_count(root: &Path) -> usize {
    let inspect = run_soll(root, &["inspect", "packages/app/src/user0.ts"]);
    edges_with_specifier(&inspect, "@demo/lib/gone")
        .iter()
        .filter(|e| e["kind"] == "Unresolved")
        .count()
}

#[test]
fn unresolved_workspace_import_is_one_edge_per_import_not_one_per_package_file() {
    let small = unresolved_repo(2, 1);
    let large = unresolved_repo(40, 1);
    assert_eq!(unresolved_edge_count(small.path()), 1);
    assert_eq!(unresolved_edge_count(large.path()), 1);
}

const EDGES_PER_UNRESOLVED_IMPORT: u64 = 2;

fn graph_edge_count(root: &Path) -> u64 {
    let affected = run_soll(
        root,
        &["affected", "--changed", "packages/lib/src/helper.ts"],
    );
    affected["data"]["edgeCount"]
        .as_u64()
        .expect("edgeCount must be a number")
}

#[test]
fn unresolved_edge_count_grows_with_importers_not_with_package_files() {
    for package_files in [2, 30] {
        let few = unresolved_repo(package_files, 2);
        let many = unresolved_repo(package_files, 5);
        assert_eq!(
            graph_edge_count(many.path()) - graph_edge_count(few.path()),
            3 * EDGES_PER_UNRESOLVED_IMPORT,
            "{package_files} package files"
        );
    }
}

#[test]
fn package_node_edge_selects_every_importer_when_any_package_file_changes() {
    let dir = unresolved_repo(5, 3);
    let root = dir.path();
    for changed in ["packages/lib/src/helper.ts", "packages/lib/src/extra4.ts"] {
        let affected = run_soll(root, &["affected", "--changed", changed]);
        let paths = affected_paths(&affected);
        for i in 0..3 {
            assert!(
                paths.contains(&format!("packages/app/src/user{i}.ts")),
                "{changed}: {affected:#}"
            );
        }
    }
}

#[test]
fn workspace_package_named_in_the_lockfile_resolves_to_its_file() {
    let dir = source_condition_repo(r#","customConditions":["@demo/source"]"#);
    let root = dir.path();
    write_file(
        root,
        "soll.toml",
        "[resolve]\ntsconfig-paths = true\npackage-manager = true\nfile-relative = true\nworkspaces = true\n",
    );
    write_file(
        root,
        "pnpm-lock.yaml",
        "lockfileVersion: '9.0'\npackages:\n  '@demo/lib@1.0.0':\n    resolution: {integrity: sha512-x==}\n",
    );
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "lockfile"]);

    let inspect = run_soll(root, &["inspect", "public/app/main.ts"]);
    assert_single_resolved_edge(&inspect, "@demo/lib", "packages/lib/src/index.ts");
}

#[test]
fn dot_specifier_resolves_to_the_directory_index() {
    let dir = source_condition_repo(r#","customConditions":["@demo/source"]"#);
    let root = dir.path();
    write_file(
        root,
        "soll.toml",
        "[resolve]\ntsconfig-paths = true\nfile-relative = true\n",
    );
    write_file(root, "public/app/core/index.ts", "export const core = 4;\n");
    write_file(
        root,
        "public/app/core/sibling.ts",
        "import { core } from \".\";\nexport const sibling = core;\n",
    );
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "dot import"]);

    let inspect = run_soll(root, &["inspect", "public/app/core/sibling.ts"]);
    assert_single_resolved_edge(&inspect, ".", "public/app/core/index.ts");
}

fn broken_manifest_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    write_file(root, "package.json", r#"{"name":"demo","private":true}"#);
    write_file(root, "soll.toml", "[resolve]\ntsconfig-paths = true\n");
    write_file(
        root,
        "packages/broken/package.json",
        "{\"compilerOptions\": ",
    );
    write_file(
        root,
        "packages/broken/src/a.ts",
        "import { chunk } from \"lodash\";\nexport const a = chunk;\n",
    );
    commit_all(root);
    dir
}

fn diagnostic_messages(envelope: &Value) -> Vec<String> {
    ["errors", "diagnostics"]
        .iter()
        .filter_map(|key| envelope[*key].as_array())
        .flatten()
        .filter_map(|d| d["message"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn resolve_error_from_a_malformed_package_json_is_unresolved_with_a_diagnostic() {
    let dir = broken_manifest_repo();
    let root = dir.path();

    let inspect = run_soll(root, &["inspect", "packages/broken/src/a.ts"]);
    let edges = edges_with_specifier(&inspect, "lodash");
    assert!(
        !edges.is_empty() && edges.iter().all(|e| e["kind"] == "Unresolved"),
        "{inspect:#}"
    );

    let affected = run_soll(root, &["affected", "--changed", "packages/broken/src/a.ts"]);
    assert!(
        diagnostic_messages(&affected)
            .iter()
            .any(|m| m.contains("lodash") && m.contains("packages/broken/package.json")),
        "{affected:#}"
    );
}

#[test]
fn bare_specifier_without_a_resolve_error_stays_external_without_a_diagnostic() {
    let dir = broken_manifest_repo();
    let root = dir.path();
    write_file(root, "packages/broken/package.json", "{}");
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "fix manifest"]);

    let affected = run_soll(root, &["affected", "--changed", "packages/broken/src/a.ts"]);
    assert!(
        !diagnostic_messages(&affected)
            .iter()
            .any(|m| m.contains("lodash")),
        "{affected:#}"
    );
}
