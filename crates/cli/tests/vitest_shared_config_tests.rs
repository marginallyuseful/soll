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
