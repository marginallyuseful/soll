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

fn affected(root: &Path, changed: &str, task: Option<&str>) -> Vec<String> {
    let mut args = vec!["affected", "--changed", changed];
    if let Some(task) = task {
        args.extend(["--task", task]);
    }
    let mut files: Vec<String> = soll(root, &args)["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect();
    files.sort();
    files
}

const TASKS: [Option<&str>; 2] = [None, Some("test")];

const TEST_FILE: &str = "import { it } from \"vitest\";\nit(\"a\", () => {});\n";

const SHARED: &str = "import { defineConfig } from \"vitest/config\";\nexport default defineConfig({ test: { setupFiles: [\"./setup.mjs\"] } });\n";
const TESTS: [&str; 2] = [
    "packages/app/src/a.test.mjs",
    "packages/app/src/b.check.mjs",
];

fn plant(package_config: &str) -> TempDir {
    repository(&[
        (
            "package.json",
            "{\"name\":\"root\",\"private\":true,\"workspaces\":[\"configs/*\",\"packages/*\"]}\n",
        ),
        (
            "configs/vitest-config/package.json",
            "{\"name\":\"@scope/vitest-config\",\"version\":\"1.0.0\",\"main\":\"index.mjs\"}\n",
        ),
        ("configs/vitest-config/index.mjs", SHARED),
        ("configs/vitest-config/setup.mjs", "export const setup = 1;\n"),
        (
            "packages/app/package.json",
            "{\"name\":\"@scope/app\",\"version\":\"1.0.0\",\"devDependencies\":{\"@scope/vitest-config\":\"workspace:*\"}}\n",
        ),
        ("packages/app/vitest.config.mjs", package_config),
        ("packages/app/src/a.test.mjs", TEST_FILE),
        ("packages/app/src/b.check.mjs", TEST_FILE),
    ])
}

fn assert_shared_change_selects(package_config: &str, expected: &[&str]) {
    let repository = plant(package_config);
    let mut missing = Vec::new();
    for task in TASKS {
        let selected = affected(repository.path(), "configs/vitest-config/index.mjs", task);
        for test in expected {
            if !selected.iter().any(|file| file == test) {
                missing.push(format!("task {task:?}: {test} missing from {selected:?}"));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

#[test]
fn package_config_that_re_exports_the_shared_config_keeps_its_tests() {
    assert_shared_change_selects(
        "export { default } from \"@scope/vitest-config\";\n",
        &TESTS[..1],
    );
}

#[test]
fn package_config_that_exports_the_imported_shared_config_keeps_its_tests() {
    assert_shared_change_selects(
        "import shared from \"@scope/vitest-config\";\nexport default shared;\n",
        &TESTS[..1],
    );
}

#[test]
fn package_config_that_reads_its_object_keeps_the_include_of_the_object() {
    let repository = plant(
        "import { defineConfig } from \"vitest/config\";\nexport default defineConfig({ test: { include: [\"**/*.check.mjs\"] } });\n",
    );
    for task in TASKS {
        let selected = affected(repository.path(), "packages/app/vitest.config.mjs", task);
        assert!(
            selected.iter().any(|file| file == TESTS[1]),
            "task {task:?}: {selected:?}"
        );
        assert!(
            !selected.iter().any(|file| file == TESTS[0]),
            "task {task:?}: a literal include stays narrow: {selected:?}"
        );
    }
}

const MERGE_IMPORT: &str = "import { mergeConfig } from \"vitest/config\";\n";
const SHARED_IMPORT: &str = "import shared from \"@scope/vitest-config\";\n";
const SHARED_WITH_INCLUDE: &str = "import { defineConfig } from \"vitest/config\";\nexport default defineConfig({ test: { include: [\"**/*.check.mjs\"], setupFiles: [\"./setup.mjs\"] } });\n";
const EXTRA_WITH_INCLUDE: &str = "export default { test: { include: [\"**/*.check.mjs\"] } };\n";

fn plant_with(shared: &str, package_config: &str, extra: &[(&str, &str)]) -> TempDir {
    let mut files = vec![
        (
            "package.json",
            "{\"name\":\"root\",\"private\":true,\"workspaces\":[\"configs/*\",\"packages/*\"]}\n",
        ),
        (
            "configs/vitest-config/package.json",
            "{\"name\":\"@scope/vitest-config\",\"version\":\"1.0.0\",\"main\":\"index.mjs\"}\n",
        ),
        ("configs/vitest-config/index.mjs", shared),
        ("configs/vitest-config/setup.mjs", "export const setup = 1;\n"),
        (
            "packages/app/package.json",
            "{\"name\":\"@scope/app\",\"version\":\"1.0.0\",\"devDependencies\":{\"@scope/vitest-config\":\"workspace:*\"}}\n",
        ),
        ("packages/app/vitest.config.mjs", package_config),
        ("packages/app/src/a.test.mjs", TEST_FILE),
        ("packages/app/src/b.check.mjs", TEST_FILE),
    ];
    files.extend_from_slice(extra);
    repository(&files)
}

fn assert_selects(repository: &TempDir, changed: &str, expected: &[&str]) {
    let mut missing = Vec::new();
    for task in TASKS {
        let selected = affected(repository.path(), changed, task);
        for test in expected {
            if !selected.iter().any(|file| file == test) {
                missing.push(format!("task {task:?}: {test} missing from {selected:?}"));
            }
        }
    }
    assert!(missing.is_empty(), "change {changed}: {missing:#?}");
}

#[test]
fn merge_config_with_an_imported_layer_keeps_the_tests_of_the_layer() {
    let config = format!(
        "{MERGE_IMPORT}{SHARED_IMPORT}import extra from \"./extra.mjs\";\nexport default mergeConfig(shared, extra);\n"
    );
    let repository = plant_with(
        SHARED,
        &config,
        &[("packages/app/extra.mjs", EXTRA_WITH_INCLUDE)],
    );
    assert_selects(&repository, "configs/vitest-config/index.mjs", &TESTS);
    assert_selects(&repository, "packages/app/extra.mjs", &TESTS[1..]);
}

#[test]
fn merge_config_with_a_shared_layer_keeps_the_tests_of_the_shared_include() {
    let config = format!(
        "{MERGE_IMPORT}{SHARED_IMPORT}export default mergeConfig(shared, {{ test: {{ name: \"app\" }} }});\n"
    );
    let repository = plant_with(SHARED_WITH_INCLUDE, &config, &[]);
    assert_selects(&repository, "configs/vitest-config/index.mjs", &TESTS);
}

#[test]
fn merge_config_with_a_named_layer_keeps_the_tests_of_the_layer() {
    let config = format!(
        "{MERGE_IMPORT}import {{ layer as renamed }} from \"./layer.mjs\";\nexport default mergeConfig({{ test: {{ name: \"app\" }} }}, renamed);\n"
    );
    let layer = "export const layer = { test: { include: [\"**/*.check.mjs\"] } };\n";
    let repository = plant_with(SHARED, &config, &[("packages/app/layer.mjs", layer)]);
    assert_selects(&repository, "packages/app/layer.mjs", &TESTS[1..]);
}

#[test]
fn imported_layer_through_a_path_alias_keeps_its_edge_next_to_the_config_edge() {
    let config = format!(
        "{MERGE_IMPORT}import extra from \"@lib/extra.mjs\";\nexport default mergeConfig({{ test: {{ name: \"app\" }} }}, extra);\n"
    );
    let tsconfig = "{\"compilerOptions\":{\"allowJs\":true,\"baseUrl\":\".\",\"paths\":{\"@lib/*\":[\"lib/*\"]}}}\n";
    let repository = plant_with(
        SHARED,
        &config,
        &[
            ("packages/app/tsconfig.json", tsconfig),
            ("packages/app/lib/extra.mjs", EXTRA_WITH_INCLUDE),
        ],
    );
    assert_selects(&repository, "packages/app/lib/extra.mjs", &TESTS);
}

#[test]
fn setup_file_of_a_shared_config_selects_the_tests_of_a_merged_config() {
    let config =
        format!("{MERGE_IMPORT}{SHARED_IMPORT}export default mergeConfig(shared, {{}});\n");
    let repository = plant(&config);
    assert_selects(&repository, "configs/vitest-config/setup.mjs", &TESTS[..1]);
}

#[test]
fn setup_file_of_a_shared_config_selects_the_tests_of_a_re_exported_config() {
    let repository = plant("export { default } from \"@scope/vitest-config\";\n");
    assert_selects(&repository, "configs/vitest-config/setup.mjs", &TESTS[..1]);
}

#[test]
fn setup_file_of_a_shared_config_selects_the_tests_of_an_imported_default() {
    let repository =
        plant("import shared from \"@scope/vitest-config\";\nexport default shared;\n");
    assert_selects(&repository, "configs/vitest-config/setup.mjs", &TESTS[..1]);
}

#[test]
fn include_with_a_relative_prefix_in_a_nested_package_matches_its_tests() {
    let repository = plant(
        "import { defineConfig } from \"vitest/config\";\nexport default defineConfig({ test: { include: [\"src/**/*.check.mjs\"] } });\n",
    );
    assert_selects(&repository, "packages/app/vitest.config.mjs", &TESTS[1..]);
}

#[test]
fn include_with_a_relative_prefix_keeps_a_test_outside_the_prefix_out() {
    let repository = plant(
        "import { defineConfig } from \"vitest/config\";\nexport default defineConfig({ test: { include: [\"lib/**/*.check.mjs\"] } });\n",
    );
    for task in TASKS {
        let selected = affected(repository.path(), "packages/app/vitest.config.mjs", task);
        assert!(
            !selected.iter().any(|file| file == TESTS[1]),
            "task {task:?}: {selected:?}"
        );
    }
}

fn selected_with_cache(root: &Path, changed: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed, "--task", "test"])
        .current_dir(root)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    value["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn edit_of_an_imported_layer_selects_the_same_tests_in_a_warm_run() {
    let config = format!(
        "{MERGE_IMPORT}import extra from \"./extra.mjs\";\nexport default mergeConfig({{ test: {{ name: \"app\" }} }}, extra);\n"
    );
    let narrow = "export default { test: { include: [\"**/*.none.mjs\"] } };\n";
    let repository = plant_with(SHARED, &config, &[("packages/app/extra.mjs", narrow)]);
    let root = repository.path();
    let cold = selected_with_cache(root, "packages/app/extra.mjs");
    assert!(!cold.iter().any(|file| file == TESTS[1]), "{cold:?}");
    std::fs::write(root.join("packages/app/extra.mjs"), EXTRA_WITH_INCLUDE).expect("an edit");
    let warm = selected_with_cache(root, "packages/app/extra.mjs");
    assert!(warm.iter().any(|file| file == TESTS[1]), "{warm:?}");
}
