use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const IMPORT_TEST: &str = "src/imported.test.ts";
const GLOBAL_TEST: &str = "src/global.test.ts";
const NESTED_TEST: &str = "src/nested.test.ts";
const IMPORT_TARGET: &str = "src/datasource.ts";
const GLOBAL_TARGET: &str = "src/plugin.ts";
const NESTED_TARGET: &str = "src/helpers.ts";

const IMPORT_SOURCE: &str = r#"import { mock, expect, it } from "bun:test";
import { query } from "./datasource";

mock.module("./datasource", () => ({ query: () => [] }));

it("queries", () => {
  expect(query).toBeDefined();
});
"#;

const GLOBAL_SOURCE: &str = r#"import { Plugin } from "./plugin";

mock.module("./plugin", () => ({ Plugin: () => null }));

it("renders", () => {
  expect(Plugin).toBeDefined();
});
"#;

const NESTED_SOURCE: &str = r#"import { help } from "./helpers";

describe("helpers", () => {
  beforeEach(() => {
    mock.module("./helpers", () => ({ help: () => 1 }));
  });

  it("helps", () => {
    expect(help).toBeDefined();
  });
});
"#;

const TARGET_SOURCE: &str =
    "export const query = 1;\nexport const Plugin = 2;\nexport const help = 3;\n";

const IMPORTERS: [(&str, &str); 3] = [
    (IMPORT_TARGET, IMPORT_TEST),
    (GLOBAL_TARGET, GLOBAL_TEST),
    (NESTED_TARGET, NESTED_TEST),
];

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

fn synthetic_repository(bun: bool) -> TempDir {
    synthetic_repository_with_config(format!("[plugins]\nbun = {bun}\n"))
}

fn synthetic_repository_with_config(soll_toml: String) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let files = [
        (
            "package.json",
            r#"{ "name": "acme-app", "private": true }"#.to_string(),
        ),
        ("soll.toml", soll_toml),
        (IMPORT_TEST, IMPORT_SOURCE.to_string()),
        (GLOBAL_TEST, GLOBAL_SOURCE.to_string()),
        (NESTED_TEST, NESTED_SOURCE.to_string()),
        (IMPORT_TARGET, TARGET_SOURCE.to_string()),
        (GLOBAL_TARGET, TARGET_SOURCE.to_string()),
        (NESTED_TARGET, TARGET_SOURCE.to_string()),
    ];
    for (path, content) in files {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "--quiet", "-m", "synthetic fixture"],
    );
    repository
}

fn soll(repository: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn selected(repository: &Path, changed: &str) -> Vec<String> {
    let envelope = soll(repository, &["affected", "--changed", changed]);
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_string))
        .collect()
}

fn resolved_targets(repository: &Path, from: &str) -> Vec<String> {
    let envelope = soll(repository, &["inspect", from]);
    envelope["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["from"] == from && edge["kind"] != "Unresolved")
        .filter_map(|edge| edge["to"].as_str().map(str::to_string))
        .collect()
}

fn unselected_importers(repository: &Path, importers: &[(&str, &str)]) -> Vec<String> {
    importers
        .iter()
        .filter(|(target, importer)| !selected(repository, target).iter().any(|p| p == importer))
        .map(|(target, importer)| format!("{importer} after a change of {target}"))
        .collect()
}

#[test]
fn bun_mock_edge_cli_affected_selects_each_importer_with_bun_off() {
    let repository = synthetic_repository(false);

    assert_eq!(
        unselected_importers(repository.path(), &IMPORTERS),
        Vec::<String>::new()
    );
}

#[test]
fn bun_mock_edge_cli_affected_selects_each_importer_with_bun_on() {
    let repository = synthetic_repository(true);

    assert_eq!(
        unselected_importers(repository.path(), &IMPORTERS),
        Vec::<String>::new()
    );
}

#[test]
fn bun_mock_edge_cli_inspect_keeps_the_static_edge_with_bun_on() {
    let repository = synthetic_repository(true);

    let missing: Vec<String> = IMPORTERS
        .iter()
        .filter(|(target, importer)| {
            !resolved_targets(repository.path(), importer).contains(&target.to_string())
        })
        .map(|(target, importer)| format!("{importer} -> {target}"))
        .collect();

    assert_eq!(missing, Vec::<String>::new());
}

#[test]
fn bun_mock_edge_cli_loads_a_soll_toml_with_the_bun_mock_detection_feature() {
    for value in [true, false] {
        let repository =
            synthetic_repository_with_config(format!("[plugins.bun]\nmock-detection = {value}\n"));
        let envelope = soll(repository.path(), &["affected", "--changed", IMPORT_TARGET]);

        assert_eq!(envelope["ok"], true, "mock-detection = {value}: {envelope}");
        assert_eq!(
            unselected_importers(repository.path(), &IMPORTERS),
            Vec::<String>::new(),
            "mock-detection = {value}"
        );
    }
}
