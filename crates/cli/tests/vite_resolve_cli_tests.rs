use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const FILES: [(&str, &str); 24] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true, "workspaces": ["web", "packages/*"] }"#,
    ),
    ("web/package.json", r#"{ "name": "@acme/web" }"#),
    ("web/tsconfig.json", "{}\n"),
    ("web/config.json", "{ \"a\": 1 }\n"),
    (
        "web/data.ts",
        "import config from \"./config\";\nexport const data = config;\n",
    ),
    (
        "web/data.test.ts",
        "import { data } from \"./data\";\nconsole.log(data);\n",
    ),
    ("web/asset.svg", "<svg/>\n"),
    (
        "web/icon.ts",
        "import icon from \"./asset.svg?original=1#icon\";\nexport const iconUrl = icon;\n",
    ),
    (
        "web/icon.test.ts",
        "import { iconUrl } from \"./icon\";\nconsole.log(iconUrl);\n",
    ),
    ("web/theme.css", "a { color: red; }\n"),
    (
        "web/style.ts",
        "import css from \"./theme.css?inline&query=foo\";\nexport const style = css;\n",
    ),
    (
        "web/style.test.ts",
        "import { style } from \"./style\";\nconsole.log(style);\n",
    ),
    ("web/worker.mjs", "export const work = 1;\n"),
    (
        "web/main.ts",
        "import Work from \"./worker?worker\";\nexport const main = Work;\n",
    ),
    (
        "web/main.test.ts",
        "import { main } from \"./main\";\nconsole.log(main);\n",
    ),
    (
        "packages/theme/package.json",
        r#"{ "name": "@acme/theme", "main": "./index.css", "exports": { ".": "./index.css", "./extra": "./extra.css" } }"#,
    ),
    ("packages/theme/index.css", "a { color: blue; }\n"),
    ("packages/theme/extra.css", "b { color: blue; }\n"),
    ("packages/theme/unrelated.css", "c { color: blue; }\n"),
    (
        "web/page.ts",
        "import \"@acme/theme\";\nimport \"@acme/theme/extra\";\nexport const page = 1;\n",
    ),
    (
        "web/page.test.ts",
        "import { page } from \"./page\";\nconsole.log(page);\n",
    ),
    (
        "web/broken.ts",
        "import broken from \"./missing.svg?original=1#icon\";\nexport const b = broken;\n",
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

fn unresolved_imports(run: &SollRun) -> Vec<&str> {
    run.errors()
        .into_iter()
        .filter(|message| message.starts_with("cannot resolve"))
        .collect()
}

fn selects(changed: &str, test: &str) -> bool {
    let repository = repository();
    let run = soll(repository.path(), changed);
    run.files().contains(&test)
}

#[test]
fn vite_resolve_cli_imports_that_vite_resolves_are_not_unresolved_imports() {
    let repository = repository();

    let run = soll(repository.path(), "web/other.ts");

    let errors = unresolved_imports(&run);
    for specifier in [
        "'./config'",
        "'./asset.svg?original=1#icon'",
        "'./theme.css?inline&query=foo'",
        "'./worker?worker'",
        "'@acme/theme'",
        "'@acme/theme/extra'",
    ] {
        assert!(
            errors.iter().all(|message| !message.contains(specifier)),
            "{specifier}: {errors:?}"
        );
    }
}

#[test]
fn vite_resolve_cli_change_to_the_resolved_file_selects_the_importing_test() {
    for (changed, test) in [
        ("web/config.json", "web/data.test.ts"),
        ("web/asset.svg", "web/icon.test.ts"),
        ("web/theme.css", "web/style.test.ts"),
        ("web/worker.mjs", "web/main.test.ts"),
        ("packages/theme/index.css", "web/page.test.ts"),
        ("packages/theme/extra.css", "web/page.test.ts"),
    ] {
        assert!(selects(changed, test), "{changed} selects {test}");
    }
}

#[test]
fn vite_resolve_cli_change_to_another_file_of_the_package_still_selects_the_importing_test() {
    assert!(selects("packages/theme/unrelated.css", "web/page.test.ts"));
}

#[test]
fn vite_resolve_cli_control_tests_without_the_import_are_not_selected() {
    for changed in [
        "web/config.json",
        "web/asset.svg",
        "web/theme.css",
        "web/worker.mjs",
        "packages/theme/index.css",
    ] {
        assert!(!selects(changed, "web/other.test.ts"), "{changed}");
    }
    assert!(!selects("web/config.json", "web/icon.test.ts"));
}

#[test]
fn vite_resolve_cli_import_of_a_missing_file_with_a_query_stays_an_error() {
    let repository = repository();

    let run = soll(repository.path(), "web/other.ts");

    let errors = unresolved_imports(&run);
    assert!(
        errors
            .iter()
            .any(|message| message.contains("'./missing.svg?original=1#icon'")),
        "{errors:?}"
    );
    assert_eq!(run.exit_code, Some(1));
}
