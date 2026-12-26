use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

fn git(repository: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(repository)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs")
        .status;
    assert!(status.success(), "git {args:?}");
}

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = repository.path();
    git(root, &["init", "--quiet"]);
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "one"]);
    repository
}

fn soll(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .arg("--no-cache")
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn targets(root: &Path, entry: &str, specifier: &str) -> Vec<(String, String)> {
    soll(root, &["inspect", entry])["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["rawSpecifier"] == specifier)
        .map(|edge| {
            (
                edge["to"].as_str().unwrap_or("").to_owned(),
                edge["kind"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

fn affected(root: &Path, changed: &str) -> Vec<String> {
    soll(root, &["affected", "--changed", changed])["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect()
}

fn resolved(target: &str) -> Vec<(String, String)> {
    vec![(target.to_owned(), "Resolved".to_owned())]
}

#[test]
fn vitest_relative_alias_replacement_resolves_from_the_config_directory() {
    let repository = repository(&[
        (
            "vitest.config.ts",
            "export default { resolve: { alias: { '@app': './src' } } };\n",
        ),
        ("src/utils.ts", "export const value = 1;\n"),
        (
            "src/main.test.ts",
            "import { value } from \"@app/utils\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "src/main.test.ts", "@app/utils"),
        resolved("src/utils.ts")
    );
    assert!(affected(root, "src/utils.ts").contains(&"src/main.test.ts".to_owned()));
}

#[test]
fn vitest_relative_alias_replacement_in_a_nested_config_resolves_from_that_config_directory() {
    let repository = repository(&[
        (
            "packages/a/vitest.config.ts",
            "export default { test: { alias: [{ find: '@a', replacement: './src' }] } };\n",
        ),
        (
            "packages/b/vitest.config.ts",
            "export default { test: {} };\n",
        ),
        ("packages/a/src/lib/index.ts", "export const value = 1;\n"),
        (
            "packages/a/test/lib.test.ts",
            "import { value } from \"@a/lib\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "packages/a/test/lib.test.ts", "@a/lib"),
        resolved("packages/a/src/lib/index.ts")
    );
}

#[test]
fn vitest_relative_alias_replacement_prefers_the_path_next_to_the_importer() {
    let repository = repository(&[
        (
            "vitest.config.ts",
            "export default { resolve: { alias: { '~helpers': './helpers' } } };\n",
        ),
        ("helpers.ts", "export const value = 1;\n"),
        ("src/helpers.ts", "export const value = 2;\n"),
        (
            "src/main.test.ts",
            "import { value } from \"~helpers\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "src/main.test.ts", "~helpers"),
        resolved("src/helpers.ts")
    );
}

#[test]
fn vitest_root_relative_alias_replacement_keeps_its_target() {
    let repository = repository(&[
        (
            "vitest.config.ts",
            "export default { resolve: { alias: { '@app': 'src' } } };\n",
        ),
        ("src/utils.ts", "export const value = 1;\n"),
        (
            "src/main.test.ts",
            "import { value } from \"@app/utils\";\nexport const check = value;\n",
        ),
    ]);
    assert_eq!(
        targets(repository.path(), "src/main.test.ts", "@app/utils"),
        resolved("src/utils.ts")
    );
}

#[test]
fn vite_relative_alias_replacement_resolves_from_the_config_directory() {
    let repository = repository(&[
        (
            "packages/app/vite.config.ts",
            "import { defineConfig } from 'vite';\nexport default defineConfig({ resolve: { alias: { '@app': './src' } } });\n",
        ),
        ("packages/app/src/utils.ts", "export const value = 1;\n"),
        (
            "packages/app/src/main.test.ts",
            "import { value } from \"@app/utils\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "packages/app/src/main.test.ts", "@app/utils"),
        resolved("packages/app/src/utils.ts")
    );
    assert!(affected(root, "packages/app/src/utils.ts")
        .contains(&"packages/app/src/main.test.ts".to_owned()));
}

#[test]
fn vitest_config_aliases_come_before_vite_config_aliases_of_the_same_directory() {
    let repository = repository(&[
        (
            "vite.config.ts",
            "export default { resolve: { alias: { '@x': './vite-target' } } };\n",
        ),
        (
            "vitest.config.ts",
            "export default { test: { alias: { '@x': './vitest-target' } } };\n",
        ),
        ("vite-target.ts", "export const value = 1;\n"),
        ("vitest-target.ts", "export const value = 2;\n"),
        (
            "x.test.ts",
            "import { value } from \"@x\";\nexport const check = value;\n",
        ),
    ]);
    assert_eq!(
        targets(repository.path(), "x.test.ts", "@x"),
        resolved("vitest-target.ts")
    );
}

#[test]
fn vitest_relative_alias_replacement_resolves_next_to_the_importer_only() {
    let repository = repository(&[
        (
            "vitest.config.ts",
            "export default { resolve: { alias: { '@rel': './src' } } };\n",
        ),
        ("pkg/sub/src/utils.ts", "export const value = 1;\n"),
        (
            "pkg/sub/rel.test.ts",
            "import { value } from \"@rel/utils\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "pkg/sub/rel.test.ts", "@rel/utils"),
        resolved("pkg/sub/src/utils.ts")
    );
    assert!(affected(root, "pkg/sub/src/utils.ts").contains(&"pkg/sub/rel.test.ts".to_owned()));
}

#[test]
fn vite_relative_alias_replacement_resolves_next_to_the_importer_only() {
    let repository = repository(&[
        (
            "vite.config.ts",
            "export default { resolve: { alias: { '@rel': './src' } } };\n",
        ),
        ("pkg/sub/src/utils.ts", "export const value = 1;\n"),
        (
            "pkg/sub/rel.test.ts",
            "import { value } from \"@rel/utils\";\nexport const check = value;\n",
        ),
    ]);
    let root = repository.path();
    assert_eq!(
        targets(root, "pkg/sub/rel.test.ts", "@rel/utils"),
        resolved("pkg/sub/src/utils.ts")
    );
    assert!(affected(root, "pkg/sub/src/utils.ts").contains(&"pkg/sub/rel.test.ts".to_owned()));
}

#[test]
fn vite_relative_alias_replacement_prefers_the_path_next_to_the_importer() {
    let repository = repository(&[
        (
            "vite.config.ts",
            "export default { resolve: { alias: { '@rel': './src' } } };\n",
        ),
        ("src/utils.ts", "export const value = 1;\n"),
        ("pkg/sub/src/utils.ts", "export const value = 2;\n"),
        (
            "pkg/sub/rel.test.ts",
            "import { value } from \"@rel/utils\";\nexport const check = value;\n",
        ),
    ]);
    assert_eq!(
        targets(repository.path(), "pkg/sub/rel.test.ts", "@rel/utils"),
        resolved("pkg/sub/src/utils.ts")
    );
}

const TSCONFIG_PATHS: &str =
    "{\"compilerOptions\":{\"baseUrl\":\".\",\"paths\":{\"@/*\":[\"src/*\"]}}}\n";
const IMPORT_UTILS: &str = "import { x } from \"@/utils\";\nexport const check = x;\n";
const EXPORT_X: &str = "export const x = 1;\n";

fn alias_config(alias: &str) -> String {
    format!("export default {{ resolve: {{ alias: {{ {alias} }} }} }};\n")
}

fn assert_selected(root: &Path, changed: &str, test: &str) {
    assert!(
        affected(root, changed).contains(&test.to_owned()),
        "{test} is not selected when {changed} changes"
    );
}

fn assert_not_linked(root: &Path, entry: &str, specifier: &str, target: &str) {
    assert!(
        !targets(root, entry, specifier)
            .iter()
            .any(|(to, _)| to == target),
        "{entry} must not import {target} through {specifier}"
    );
}

fn tsconfig_paths_beside_vite_alias(replacement: &str) {
    let repository = repository(&[
        ("package.json", "{\"name\":\"root\",\"private\":true}\n"),
        ("tsconfig.json", TSCONFIG_PATHS),
        (
            "vite.config.ts",
            &alias_config(&format!("'@': '{replacement}'")),
        ),
        ("src/utils.ts", EXPORT_X),
        ("lib/utils.ts", "export const x = 2;\n"),
        ("test/a.test.ts", IMPORT_UTILS),
    ]);
    let root = repository.path();
    assert_selected(root, "src/utils.ts", "test/a.test.ts");
    assert_selected(root, "lib/utils.ts", "test/a.test.ts");
}

#[test]
fn vite_alias_to_a_bare_folder_keeps_the_tsconfig_paths_edge_of_main() {
    tsconfig_paths_beside_vite_alias("lib");
}

#[test]
fn vite_alias_to_a_relative_folder_keeps_the_tsconfig_paths_edge_of_main() {
    tsconfig_paths_beside_vite_alias("./lib");
}

fn package_with_alias_beside_package_with_paths(alias_config_file: &str) {
    let repository = repository(&[
        ("package.json", "{\"name\":\"root\",\"private\":true}\n"),
        ("packages/a/package.json", "{\"name\":\"a\"}\n"),
        (alias_config_file, &alias_config("'@': './src'")),
        ("packages/a/src/utils.ts", EXPORT_X),
        ("packages/b/package.json", "{\"name\":\"b\"}\n"),
        ("packages/b/tsconfig.json", TSCONFIG_PATHS),
        ("packages/b/src/utils.ts", "export const x = 2;\n"),
        ("packages/b/test/b.test.ts", IMPORT_UTILS),
    ]);
    let root = repository.path();
    assert_selected(root, "packages/b/src/utils.ts", "packages/b/test/b.test.ts");
    assert_not_linked(
        root,
        "packages/b/test/b.test.ts",
        "@/utils",
        "packages/a/src/utils.ts",
    );
}

#[test]
fn vite_config_of_one_package_does_not_capture_the_imports_of_another_package() {
    package_with_alias_beside_package_with_paths("packages/a/vite.config.ts");
}

#[test]
fn vitest_config_of_one_package_does_not_capture_the_imports_of_another_package() {
    package_with_alias_beside_package_with_paths("packages/a/vitest.config.ts");
}

#[test]
fn vite_alias_of_a_workspace_package_name_keeps_the_workspace_edge_in_another_package() {
    let repository = repository(&[
        (
            "package.json",
            "{\"name\":\"root\",\"private\":true,\"workspaces\":[\"packages/*\"]}\n",
        ),
        (
            "packages/shared/package.json",
            "{\"name\":\"@o/shared\",\"main\":\"src/index.ts\"}\n",
        ),
        ("packages/shared/src/index.ts", EXPORT_X),
        (
            "packages/app/package.json",
            "{\"name\":\"app\",\"dependencies\":{\"@o/shared\":\"*\"}}\n",
        ),
        (
            "packages/app/vite.config.ts",
            &alias_config("'@o/shared': './stub'"),
        ),
        ("packages/app/stub/index.ts", "export const x = 2;\n"),
        (
            "packages/c/package.json",
            "{\"name\":\"c\",\"dependencies\":{\"@o/shared\":\"*\"}}\n",
        ),
        (
            "packages/c/test/c.test.ts",
            "import { x } from \"@o/shared\";\nexport const check = x;\n",
        ),
    ]);
    let root = repository.path();
    assert_selected(
        root,
        "packages/shared/src/index.ts",
        "packages/c/test/c.test.ts",
    );
    assert_not_linked(
        root,
        "packages/c/test/c.test.ts",
        "@o/shared",
        "packages/app/stub/index.ts",
    );
}

#[test]
fn vite_alias_of_a_package_imports_name_keeps_the_package_imports_edge() {
    let repository = repository(&[
        (
            "package.json",
            "{\"name\":\"root\",\"imports\":{\"#u\":\"./src/utils.ts\"}}\n",
        ),
        ("vite.config.ts", &alias_config("'#u': './lib/utils'")),
        ("src/utils.ts", EXPORT_X),
        ("lib/utils.ts", "export const x = 2;\n"),
        (
            "test/a.test.ts",
            "import { x } from \"#u\";\nexport const check = x;\n",
        ),
    ]);
    let root = repository.path();
    assert_selected(root, "src/utils.ts", "test/a.test.ts");
    assert_selected(root, "lib/utils.ts", "test/a.test.ts");
}

#[test]
fn vite_alias_array_in_an_mts_config_keeps_the_tsconfig_paths_edge() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"root\",\"private\":true}\n"),
        ("tsconfig.json", TSCONFIG_PATHS),
        (
            "vite.config.mts",
            "export default { resolve: { alias: [{ find: '@', replacement: './lib' }] } };\n",
        ),
        ("src/utils.ts", EXPORT_X),
        ("lib/utils.ts", "export const x = 2;\n"),
        ("test/a.test.ts", IMPORT_UTILS),
    ]);
    let root = repository.path();
    assert_selected(root, "src/utils.ts", "test/a.test.ts");
    assert_selected(root, "lib/utils.ts", "test/a.test.ts");
}

#[test]
fn vite_config_in_an_examples_folder_does_not_capture_the_root_test() {
    let repository = repository(&[
        (
            "tsconfig.json",
            "{\"compilerOptions\":{\"baseUrl\":\".\",\"paths\":{\"@/*\":[\"app/*\"]}}}\n",
        ),
        (
            "examples/demo/vite.config.ts",
            &alias_config("'@': './src'"),
        ),
        ("examples/demo/src/utils.ts", EXPORT_X),
        ("app/utils.ts", "export const x = 2;\n"),
        ("test/a.test.ts", IMPORT_UTILS),
    ]);
    let root = repository.path();
    assert_selected(root, "app/utils.ts", "test/a.test.ts");
    assert_not_linked(
        root,
        "test/a.test.ts",
        "@/utils",
        "examples/demo/src/utils.ts",
    );
}

#[test]
fn vite_alias_of_the_same_folder_is_added_when_the_vitest_alias_misses() {
    let repository = repository(&[
        (
            "tsconfig.json",
            "{\"compilerOptions\":{\"baseUrl\":\".\",\"paths\":{\"@/*\":[\"app/*\"]}}}\n",
        ),
        ("vitest.config.ts", &alias_config("'@': 'nowhere'")),
        ("vite.config.ts", &alias_config("'@': 'lib'")),
        ("lib/utils.ts", EXPORT_X),
        ("app/utils.ts", "export const x = 2;\n"),
        ("test/a.test.ts", IMPORT_UTILS),
    ]);
    let root = repository.path();
    assert_selected(root, "app/utils.ts", "test/a.test.ts");
    assert_selected(root, "lib/utils.ts", "test/a.test.ts");
}

fn alias_above_the_root(config_file: &str) {
    let repository = repository(&[
        (config_file, &alias_config("'@app': '../../outside'")),
        ("outside/utils.ts", EXPORT_X),
        (
            "test/a.test.ts",
            "import { x } from \"@app/utils\";\nexport const check = x;\n",
        ),
    ]);
    let root = repository.path();
    assert_not_linked(root, "test/a.test.ts", "@app/utils", "outside/utils.ts");
    assert!(!affected(root, "outside/utils.ts").contains(&"test/a.test.ts".to_owned()));
}

#[test]
fn vite_alias_above_the_root_does_not_resolve_to_a_file_inside_the_repository() {
    alias_above_the_root("vite.config.ts");
}

#[test]
fn vitest_alias_above_the_root_does_not_resolve_to_a_file_inside_the_repository() {
    alias_above_the_root("vitest.config.ts");
}

fn soll_warm_affected(root: &Path, changed: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect()
}

fn warm_run_after_an_edit_of_a_config_alias(config_file: &str) {
    let repository = repository(&[
        (".gitignore", ".soll/\n"),
        (config_file, &alias_config("'@app': './one'")),
        ("one/u.ts", EXPORT_X),
        ("two/u.ts", "export const x = 2;\n"),
        (
            "test/a.test.ts",
            "import { x } from \"@app/u\";\nexport const check = x;\n",
        ),
    ]);
    let root = repository.path();
    assert!(soll_warm_affected(root, "one/u.ts").contains(&"test/a.test.ts".to_owned()));
    std::fs::write(root.join(config_file), alias_config("'@app': './two'")).expect("the config");
    git(root, &["commit", "--quiet", "--all", "-m", "alias"]);
    let cold = affected(root, "two/u.ts");
    let warm = soll_warm_affected(root, "two/u.ts");
    assert!(
        cold.contains(&"test/a.test.ts".to_owned()),
        "cold: {cold:?}"
    );
    assert_eq!(warm, cold);
}

#[test]
fn warm_run_after_an_edit_of_a_vite_config_alias_selects_the_new_target() {
    warm_run_after_an_edit_of_a_config_alias("vite.config.ts");
}

#[test]
fn warm_run_after_an_edit_of_a_vitest_config_alias_selects_the_new_target() {
    warm_run_after_an_edit_of_a_config_alias("vitest.config.ts");
}

fn sorted(mut edges: Vec<(String, String)>) -> Vec<(String, String)> {
    edges.sort();
    edges
}

#[test]
fn edge_of_main_stays_next_to_the_edge_of_a_vite_alias() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"root\",\"private\":true}\n"),
        ("tsconfig.json", TSCONFIG_PATHS),
        ("vite.config.ts", &alias_config("'@': './lib'")),
        ("src/utils.ts", EXPORT_X),
        ("lib/utils.ts", "export const x = 2;\n"),
        ("test/a.test.ts", IMPORT_UTILS),
    ]);
    assert_eq!(
        sorted(targets(repository.path(), "test/a.test.ts", "@/utils")),
        vec![
            ("lib/utils.ts".to_owned(), "Resolved".to_owned()),
            ("src/utils.ts".to_owned(), "Resolved".to_owned()),
        ]
    );
}

#[test]
fn edge_of_a_vitest_alias_stays_next_to_the_edge_of_a_vite_alias() {
    let repository = repository(&[
        ("vitest.config.ts", &alias_config("'@': 'src'")),
        ("vite.config.ts", &alias_config("'@': './lib'")),
        ("src/utils.ts", EXPORT_X),
        ("lib/utils.ts", "export const x = 2;\n"),
        ("test/a.test.ts", IMPORT_UTILS),
    ]);
    assert_eq!(
        sorted(targets(repository.path(), "test/a.test.ts", "@/utils")),
        vec![
            ("lib/utils.ts".to_owned(), "Resolved".to_owned()),
            ("src/utils.ts".to_owned(), "Resolved".to_owned()),
        ]
    );
}

#[test]
fn vite_configs_of_one_folder_add_the_edge_of_each_config() {
    let repository = repository(&[
        ("vite.config.ts", &alias_config("'@app': './one'")),
        ("vite.config.js", &alias_config("'@app': './two'")),
        ("one/u.ts", EXPORT_X),
        ("two/u.ts", "export const x = 2;\n"),
        (
            "test/a.test.ts",
            "import { x } from \"@app/u\";\nexport const check = x;\n",
        ),
    ]);
    let root = repository.path();
    assert_selected(root, "one/u.ts", "test/a.test.ts");
    assert_selected(root, "two/u.ts", "test/a.test.ts");
}
