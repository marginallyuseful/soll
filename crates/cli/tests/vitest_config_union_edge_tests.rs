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

fn edges(root: &Path, entry: &str) -> Vec<String> {
    let mut edges: Vec<String> = soll(root, &["inspect", entry])["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .map(|edge| {
            format!(
                "{} {} {}",
                edge["to"].as_str().unwrap_or(""),
                edge["kind"].as_str().unwrap_or(""),
                edge["rawSpecifier"].as_str().unwrap_or("")
            )
        })
        .collect();
    edges.sort();
    edges
}

const TASKS: [Option<&str>; 2] = [None, Some("test")];

fn assert_selects(root: &Path, changed: &str, expected: &[&str]) {
    let mut missing = Vec::new();
    for task in TASKS {
        let selected = affected(root, changed, task);
        for path in expected {
            if !selected.iter().any(|file| file == path) {
                missing.push(format!("task {task:?}: {path} missing from {selected:?}"));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

fn assert_edges_keep(root: &Path, entry: &str, kept: &[&str]) {
    let found = edges(root, entry);
    for edge in kept {
        assert!(
            found.iter().any(|candidate| candidate == edge),
            "{entry}: edge {edge:?} missing from {found:?}"
        );
    }
}

fn assert_edges_equal(root: &Path, entry: &str, expected: &[&str]) {
    let mut expected: Vec<String> = expected.iter().map(|edge| (*edge).to_owned()).collect();
    expected.sort();
    assert_eq!(edges(root, entry), expected, "{entry}");
}

const TEST_FILE: &str = "import { it } from \"vitest\";\nit(\"a\", () => {});\n";

#[test]
fn function_config_with_projects_in_one_return_keeps_the_default_include() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        ("src/x.test.ts", TEST_FILE),
        (
            "vitest.config.ts",
            "export default defineConfig(() => {\n  if (process.env.CI) {\n    return { test: { projects: [{ test: { include: [\"ci/**/*.ts\"] } }] } };\n  }\n  return {};\n});\n",
        ),
    ]);
    let root = repository.path();
    assert_edges_equal(root, "src/x.test.ts", &["vitest.config.ts Resolved "]);
    assert_edges_keep(root, "vitest.config.ts", &["vitest.config.ts Resolved "]);
    assert_selects(root, "vitest.config.ts", &["src/x.test.ts"]);
}

#[test]
fn function_config_with_projects_in_one_return_and_include_in_another_keeps_both() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        ("src/x.test.ts", TEST_FILE),
        ("extra/y.check.ts", TEST_FILE),
        (
            "vitest.config.ts",
            "export default defineConfig(({ mode }) => {\n  if (mode === \"a\") {\n    return { test: { projects: [{ test: { include: [\"ci/**/*.ts\"] } }] } };\n  }\n  return { test: { include: [\"extra/**/*.check.ts\"] } };\n});\n",
        ),
    ]);
    let root = repository.path();
    assert_edges_equal(root, "src/x.test.ts", &["vitest.config.ts Resolved "]);
    assert_selects(
        root,
        "vitest.config.ts",
        &["src/x.test.ts", "extra/y.check.ts"],
    );
}

#[test]
fn merge_config_with_projects_in_the_second_object_keeps_include_and_default() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        ("src/x.test.ts", TEST_FILE),
        ("extra/y.check.ts", TEST_FILE),
        ("setup.ts", "export const setup = 1;\n"),
        (
            "vitest.config.ts",
            "export default mergeConfig(\n  { test: { include: [\"extra/**/*.check.ts\"], setupFiles: [\"./setup.ts\"] } },\n  { test: { projects: [{ test: { include: [\"ci/**/*.ts\"] } }] } },\n);\n",
        ),
    ]);
    let root = repository.path();
    assert_edges_equal(root, "src/x.test.ts", &["vitest.config.ts Resolved "]);
    assert_edges_keep(
        root,
        "vitest.config.ts",
        &["setup.ts Resolved ", "vitest.config.ts Resolved "],
    );
    assert_selects(
        root,
        "vitest.config.ts",
        &["src/x.test.ts", "extra/y.check.ts"],
    );
    assert_selects(root, "setup.ts", &["src/x.test.ts", "extra/y.check.ts"]);
}

const API_FILES: [(&str, &str); 4] = [
    (
        "tsconfig.json",
        "{\"compilerOptions\":{\"baseUrl\":\".\",\"paths\":{\"@api\":[\"src/api.ts\"]}},\"include\":[\"src\"]}\n",
    ),
    ("src/api.ts", "export const a = 1;\n"),
    ("src/api.mock.ts", "export const a = 2;\n"),
    (
        "src/x.test.ts",
        "import { a } from \"@api\";\nexport const b = a;\n",
    ),
];

fn api_repository(config: &str) -> TempDir {
    let mut files = API_FILES.to_vec();
    files.push(("vitest.config.ts", config));
    repository(&files)
}

#[test]
fn function_config_alias_does_not_replace_the_tsconfig_path_edge() {
    let repository = api_repository(
        "export default defineConfig(({ mode }) => {\n  if (mode === \"mock\") {\n    return { test: { alias: [{ find: \"@api\", replacement: \"src/api.mock\" }] } };\n  }\n  return {};\n});\n",
    );
    let root = repository.path();
    assert_edges_equal(
        root,
        "src/x.test.ts",
        &[
            "src/api.ts Resolved @api",
            "tsconfig.json Resolved ",
            "tsconfig.json Resolved ",
            "tsconfig.json Resolved ",
            "vitest.config.ts Resolved ",
        ],
    );
    assert_edges_keep(
        root,
        "vitest.config.ts",
        &["tsconfig.json Resolved ", "vitest.config.ts Resolved "],
    );
    assert_selects(root, "src/api.ts", &["src/x.test.ts"]);
}

#[test]
fn merge_config_alias_does_not_replace_the_tsconfig_path_edge() {
    let repository = api_repository(
        "export default mergeConfig(base, { resolve: { alias: { \"@api\": \"src/api.mock.ts\" } } });\n",
    );
    let root = repository.path();
    assert_edges_equal(
        root,
        "src/x.test.ts",
        &[
            "src/api.ts Resolved @api",
            "tsconfig.json Resolved ",
            "tsconfig.json Resolved ",
            "tsconfig.json Resolved ",
            "vitest.config.ts Resolved ",
        ],
    );
    assert_edges_keep(
        root,
        "vitest.config.ts",
        &["tsconfig.json Resolved ", "vitest.config.ts Resolved "],
    );
    assert_selects(root, "src/api.ts", &["src/x.test.ts"]);
}

#[test]
fn plain_object_config_alias_stays_read() {
    let repository = api_repository(
        "export default { test: { alias: [{ find: \"@api\", replacement: \"src/api.mock\" }] } };\n",
    );
    let root = repository.path();
    assert_selects(root, "src/api.mock.ts", &["src/x.test.ts"]);
}

#[test]
fn playwright_config_keeps_the_spec_link_when_a_fixture_file_imports_the_test_package() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "config/playwright.config.ts",
            "import { defineConfig } from \"@playwright/test\";\nexport default defineConfig({ testDir: \"../e2e\" });\n",
        ),
        (
            "config/fixtures.ts",
            "import { test as base } from \"@playwright/test\";\nexport const test = base;\n",
        ),
        (
            "config/auth.setup.ts",
            "import { test as setup } from \"@playwright/test\";\nsetup(\"auth\", async () => {});\n",
        ),
        (
            "e2e/a.spec.ts",
            "import { test } from \"@playwright/test\";\ntest(\"a\", async () => {});\n",
        ),
    ]);
    let root = repository.path();
    assert_selects(root, "config/playwright.config.ts", &["e2e/a.spec.ts"]);
}
