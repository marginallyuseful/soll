use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const FILES: [(&str, &str); 7] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true }"#,
    ),
    ("tsconfig.json", "{}\n"),
    ("web/add.wasm", "binary\n"),
    (
        "web/main.ts",
        "import init from \"./add.wasm?init\";\nexport const main = init;\n",
    ),
    (
        "web/main.test.ts",
        "import { main } from \"./main\";\nconsole.log(main);\n",
    ),
    ("web/other.ts", "export const other = 1;\n"),
    (
        "web/other.test.ts",
        "import { other } from \"./other\";\nconsole.log(other);\n",
    ),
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
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    repository
}

struct SollRun {
    exit_code: Option<i32>,
    envelope: Value,
}

impl SollRun {
    fn errors(&self) -> Vec<&str> {
        self.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
            .iter()
            .filter_map(|error| error["message"].as_str())
            .collect()
    }

    fn files(&self) -> Vec<&str> {
        self.envelope["data"]["files"]
            .as_array()
            .expect("the data has files")
            .iter()
            .filter_map(|entry| entry["path"].as_str())
            .collect()
    }
}

fn soll(repository: &Path, changed: &str) -> SollRun {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--strict",
            "--task",
            "test",
            "--changed",
            changed,
        ])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    SollRun {
        exit_code: output.status.code(),
        envelope: serde_json::from_str(&stdout)
            .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}")),
    }
}

#[test]
fn vite_query_cli_import_with_the_init_suffix_is_not_an_unresolved_import() {
    let repository = repository();

    let run = soll(repository.path(), "web/add.wasm");

    assert_eq!(run.errors(), Vec::<&str>::new());
    assert_eq!(run.exit_code, Some(0));
}

#[test]
fn vite_query_cli_change_to_the_file_selects_the_importing_test() {
    let repository = repository();

    let run = soll(repository.path(), "web/add.wasm");

    assert!(
        run.files().contains(&"web/main.test.ts"),
        "{:?}",
        run.files()
    );
}

#[test]
fn vite_query_cli_control_test_without_the_import_is_not_selected() {
    let repository = repository();

    let run = soll(repository.path(), "web/add.wasm");

    assert!(
        !run.files().contains(&"web/other.test.ts"),
        "{:?}",
        run.files()
    );
}
