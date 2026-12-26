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

const SPEC: &str = "import { test } from \"@playwright/test\";\ntest(\"a\", async () => {});\n";

fn config(options: &str) -> String {
    format!(
        "import {{ defineConfig }} from \"@playwright/test\";\nexport default defineConfig({{ {options} }});\n"
    )
}

fn owner_repository() -> TempDir {
    repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "conf/playwright.config.ts",
            &config("testDir: \"../tests\""),
        ),
        (
            "zz-long-suite/playwright.config.ts",
            &config("testMatch: \"**/*.e2e.ts\""),
        ),
        ("zz-long-suite/a.e2e.ts", SPEC),
        ("tests/x.spec.ts", SPEC),
    ])
}

fn assert_rejects(root: &Path, changed: &str, rejected: &str) {
    let mut found = Vec::new();
    for task in TASKS {
        let selected = affected(root, changed, task);
        if selected.iter().any(|file| file == rejected) {
            found.push(format!("task {task:?}: {rejected} in {selected:?}"));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn config_with_a_test_dir_owns_a_spec_when_another_config_cannot_match_it() {
    let repository = owner_repository();
    assert_selects(
        repository.path(),
        "conf/playwright.config.ts",
        &["tests/x.spec.ts"],
    );
}

#[test]
fn config_with_a_test_match_that_cannot_match_a_spec_does_not_select_it() {
    let repository = owner_repository();
    assert_rejects(
        repository.path(),
        "zz-long-suite/playwright.config.ts",
        "tests/x.spec.ts",
    );
}

#[test]
fn config_with_a_test_match_still_selects_the_files_that_it_matches() {
    let repository = owner_repository();
    assert_selects(
        repository.path(),
        "zz-long-suite/playwright.config.ts",
        &["zz-long-suite/a.e2e.ts"],
    );
}

#[test]
fn config_with_a_test_match_array_with_a_pattern_that_matches_the_spec_selects_it() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "conf/playwright.config.ts",
            &config("testDir: \"../tests\", testMatch: [\"**/*.e2e.ts\", \"**/*.spec.ts\"]"),
        ),
        ("tests/x.spec.ts", SPEC),
    ]);
    assert_selects(
        repository.path(),
        "conf/playwright.config.ts",
        &["tests/x.spec.ts"],
    );
}

#[test]
fn config_with_a_non_literal_test_match_keeps_the_spec_link() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        (
            "conf/playwright.config.ts",
            &config("testDir: \"../tests\", testMatch: process.env.PATTERN"),
        ),
        ("tests/x.spec.ts", SPEC),
    ]);
    assert_selects(
        repository.path(),
        "conf/playwright.config.ts",
        &["tests/x.spec.ts"],
    );
}

#[test]
fn spec_import_of_a_config_resolved_by_another_reducer_keeps_its_edge() {
    let repository = repository(&[
        ("package.json", "{\"name\":\"r\"}\n"),
        ("conf/playwright.config.ts", &config("testDir: \"../tests\"")),
        (
            "zz-long-suite/playwright.config.ts",
            &config("testMatch: \"**/*.e2e.ts\""),
        ),
        (
            "tests/x.spec.ts",
            "import { test } from \"@playwright/test\";\nimport \"../zz-long-suite/playwright.config\";\ntest(\"a\", async () => {});\n",
        ),
    ]);
    let root = repository.path();
    assert_edges_keep(
        root,
        "tests/x.spec.ts",
        &["zz-long-suite/playwright.config.ts Resolved ../zz-long-suite/playwright.config"],
    );
    assert_selects(
        root,
        "zz-long-suite/playwright.config.ts",
        &["tests/x.spec.ts"],
    );
    assert_selects(root, "conf/playwright.config.ts", &["tests/x.spec.ts"]);
}
