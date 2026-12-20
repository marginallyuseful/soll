use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const AUTOMOCK_TEST: &str = "src/automock.test.ts";
const FACTORY_TEST: &str = "src/factory.test.tsx";
const ACTUAL_TEST: &str = "src/actual.test.ts";
const AUTOMOCK_TARGET: &str = "src/datasource.ts";
const FACTORY_TARGET: &str = "src/plugin.tsx";
const ACTUAL_TARGET: &str = "src/helpers.ts";

const AUTOMOCK_SOURCE: &str = r#"import { query } from "./datasource";

jest.mock("./datasource");

it("queries", () => {
  expect(query).toBeDefined();
});
"#;

const FACTORY_SOURCE: &str = r#"import { Plugin } from "./plugin";

jest.mock("./plugin", () => ({ Plugin: () => null }));

it("renders", () => {
  expect(Plugin).toBeDefined();
});
"#;

const ACTUAL_SOURCE: &str = r#"jest.mock("./helpers");

it("keeps the actual module", () => {
  const actual = jest.requireActual("./helpers");
  expect(actual).toBeDefined();
});
"#;

const TARGET_SOURCE: &str = "export const query = 1;\nexport const Plugin = 2;\n";

const STATIC_IMPORTERS: [(&str, &str); 2] = [
    (AUTOMOCK_TARGET, AUTOMOCK_TEST),
    (FACTORY_TARGET, FACTORY_TEST),
];

const ALL_IMPORTERS: [(&str, &str); 3] = [
    (AUTOMOCK_TARGET, AUTOMOCK_TEST),
    (FACTORY_TARGET, FACTORY_TEST),
    (ACTUAL_TARGET, ACTUAL_TEST),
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

fn synthetic_repository(jest: bool) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let files = [
        (
            "package.json",
            r#"{ "name": "acme-app", "private": true }"#.to_string(),
        ),
        ("soll.toml", format!("[plugins]\njest = {jest}\n")),
        (AUTOMOCK_TEST, AUTOMOCK_SOURCE.to_string()),
        (FACTORY_TEST, FACTORY_SOURCE.to_string()),
        (ACTUAL_TEST, ACTUAL_SOURCE.to_string()),
        (AUTOMOCK_TARGET, TARGET_SOURCE.to_string()),
        (FACTORY_TARGET, TARGET_SOURCE.to_string()),
        (ACTUAL_TARGET, TARGET_SOURCE.to_string()),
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
fn jest_mock_edge_cli_affected_selects_each_importer_with_jest_off() {
    let repository = synthetic_repository(false);

    assert_eq!(
        unselected_importers(repository.path(), &STATIC_IMPORTERS),
        Vec::<String>::new()
    );
}

#[test]
fn jest_mock_edge_cli_affected_selects_each_importer_with_jest_on() {
    let repository = synthetic_repository(true);

    assert_eq!(
        unselected_importers(repository.path(), &ALL_IMPORTERS),
        Vec::<String>::new()
    );
}

#[test]
fn jest_mock_edge_cli_inspect_keeps_the_static_edge_with_jest_on() {
    let repository = synthetic_repository(true);

    let missing: Vec<String> = STATIC_IMPORTERS
        .iter()
        .filter(|(target, importer)| {
            !resolved_targets(repository.path(), importer).contains(&target.to_string())
        })
        .map(|(target, importer)| format!("{importer} -> {target}"))
        .collect();

    assert_eq!(missing, Vec::<String>::new());
}
