use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const SOLL_TOML: &str = "[plugins]\nvitest = true\n";
const PACKAGE_JSON: &str = r#"{ "name": "acme-app", "private": true }"#;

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

fn repository_with(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let mut all = vec![("soll.toml", SOLL_TOML), ("package.json", PACKAGE_JSON)];
    all.extend_from_slice(files);
    for (path, content) in all {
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

fn affected(repository: &Path, changed: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    let mut paths: Vec<String> = envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect();
    paths.sort_unstable();
    paths
}

fn tests_in(paths: &[String]) -> Vec<&str> {
    paths
        .iter()
        .map(String::as_str)
        .filter(|path| path.contains(".test."))
        .collect()
}

const TEST_OF_A: &str = "import { describe, it } from \"vitest\";\nimport \"./a\";\n\ndescribe(\"a\", () => {\n  it(\"runs\", () => {});\n});\n";

#[test]
fn vitest_edge_asset_import_selects_the_test_of_the_importer() {
    let repository = repository_with(&[
        (
            "a.ts",
            "import logo from \"./logo.png\";\nexport const a = logo;\n",
        ),
        ("a.test.ts", TEST_OF_A),
        ("logo.png", "synthetic-png-1"),
    ]);
    std::fs::write(repository.path().join("logo.png"), "synthetic-png-2").unwrap();

    let paths = affected(repository.path(), "logo.png");

    assert_eq!(tests_in(&paths), vec!["a.test.ts"], "{paths:?}");
}

#[test]
fn vitest_edge_url_query_import_selects_the_test_of_the_importer() {
    let repository = repository_with(&[
        (
            "a.ts",
            "import u from \"./font.woff2?url\";\nexport const a = u;\n",
        ),
        ("a.test.ts", TEST_OF_A),
        ("font.woff2", "synthetic-font-1"),
    ]);
    std::fs::write(repository.path().join("font.woff2"), "synthetic-font-2").unwrap();

    let paths = affected(repository.path(), "font.woff2");

    assert_eq!(tests_in(&paths), vec!["a.test.ts"], "{paths:?}");
}

fn setup_files_repository() -> TempDir {
    repository_with(&[
        (
            "one/vitest.config.ts",
            "export default { test: { setupFiles: [\"./setup.ts\"] } };\n",
        ),
        ("one/setup.ts", "import \"./helper\";\n"),
        ("one/helper.ts", "export const helper = 1;\n"),
        ("one/x.ts", "export const x = 1;\n"),
        ("one/x.test.ts", "import \"./x\";\n"),
        ("one/y.test.ts", "export {};\n"),
        (
            "two/vitest.config.ts",
            "export default { test: { include: [\"**/*.test.ts\"] } };\n",
        ),
        ("two/z.ts", "export const z = 1;\n"),
        ("two/z.test.ts", "import \"./z\";\n"),
    ])
}

fn assert_setup_change_selects_only_project_one(changed: &str) {
    let repository = setup_files_repository();
    std::fs::write(
        repository.path().join(changed),
        format!(
            "{}// edit\n",
            std::fs::read_to_string(repository.path().join(changed)).unwrap()
        ),
    )
    .unwrap();

    let paths = affected(repository.path(), changed);

    assert_eq!(
        tests_in(&paths),
        vec!["one/x.test.ts", "one/y.test.ts"],
        "{paths:?}"
    );
}

#[test]
fn vitest_edge_setup_file_change_selects_every_test_of_its_project_only() {
    assert_setup_change_selects_only_project_one("one/setup.ts");
}

#[test]
fn vitest_edge_setup_helper_change_selects_every_test_of_its_project_only() {
    assert_setup_change_selects_only_project_one("one/helper.ts");
}

#[test]
fn vitest_edge_automock_target_change_selects_the_test() {
    let repository = repository_with(&[
        (
            "a.test.ts",
            "import { vi, it } from \"vitest\";\nimport { a } from \"./a\";\n\nvi.mock(\"./dep\");\n\nit(\"runs\", () => a);\n",
        ),
        ("a.ts", "import { dep } from \"./dep\";\nexport const a = dep;\n"),
        ("dep.ts", "export const dep = 1;\n"),
    ]);
    std::fs::write(repository.path().join("dep.ts"), "export const dep = 2;\n").unwrap();

    let paths = affected(repository.path(), "dep.ts");

    assert_eq!(tests_in(&paths), vec!["a.test.ts"], "{paths:?}");
}
