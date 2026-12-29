use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const FILES: [(&str, &str); 6] = [
    (
        ".github/workflows/ci.yml",
        "on: push\njobs:\n  site:\n    runs-on: ubuntu-latest\n    steps:\n      - run: pnpm --filter www build\n",
    ),
    (
        "package.json",
        "{\"name\":\"root\",\"private\":true,\"workspaces\":[\"www\"]}\n",
    ),
    ("www/package.json", "{\"name\":\"www\",\"private\":true}\n"),
    ("www/src/page.ts", "export const page = 1;\n"),
    ("app/entry.ts", "import \"www\";\nexport const entry = 1;\n"),
    ("docs/note.txt", "x\n"),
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

fn repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in FILES {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "-q", "-m", "synthetic fixture"],
    );
    repository
}

fn selected(changed: &str) -> BTreeSet<String> {
    let repository = repository();
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn a_word_of_a_run_step_that_names_a_package_does_not_select_the_workflow() {
    let files = selected("www/src/page.ts");
    assert!(!files.contains(".github/workflows/ci.yml"), "{files:?}");
}

#[test]
fn an_unresolved_import_of_a_package_name_still_selects_the_importer() {
    let files = selected("www/src/page.ts");
    assert!(files.contains("app/entry.ts"), "{files:?}");
}

#[test]
fn words_of_a_run_step_that_name_no_file_store_no_placeholder_edge() {
    let repository = repository();
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", ".github/workflows/ci.yml", "--no-cache"])
        .current_dir(repository.path())
        .output()
        .expect("soll runs");
    let inspected: Value = serde_json::from_slice(&output.stdout).expect("a JSON envelope");
    let placeholders: Vec<&Value> = inspected["data"]["edges"]
        .as_array()
        .expect("the data has edges")
        .iter()
        .filter(|edge| edge["from"] == ".github/workflows/ci.yml" && edge["kind"] == "Unresolved")
        .collect();
    assert!(placeholders.is_empty(), "{placeholders:?}");
}
