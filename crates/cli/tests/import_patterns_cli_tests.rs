use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const FILES: [(&str, &str); 17] = [
    (
        "package.json",
        r#"{ "name": "acme-root", "private": true, "workspaces": ["apps/*"] }"#,
    ),
    ("apps/web/package.json", r#"{ "name": "@acme/web" }"#),
    (
        "apps/web/src/loader.ts",
        "export const load = (name: string) => import(`./views/${name}.js`);\n",
    ),
    (
        "apps/web/src/loader.test.ts",
        "import { load } from \"./loader\";\nconsole.log(load);\n",
    ),
    (
        "apps/web/src/nested/deep.ts",
        "export const deep = (name: string) => import(`../views/${name}.js?raw`);\n",
    ),
    (
        "apps/web/src/nested/deep.test.ts",
        "import { deep } from \"./deep\";\nconsole.log(deep);\n",
    ),
    ("apps/web/src/views/a.js", "export default 1;\n"),
    ("apps/web/src/views/b.js", "export default 2;\n"),
    ("apps/web/src/outside.js", "export default 3;\n"),
    (
        "apps/web/src/control.test.ts",
        "import \"./control\";\n",
    ),
    ("apps/web/src/control.ts", "export const control = 1;\n"),
    (
        "apps/web/__tests__/serve.ts",
        "import path from \"node:path\";\nimport { root } from \"./root\";\nexport const start = () => import(path.resolve(root, \"server.js\"));\n",
    ),
    ("apps/web/__tests__/root.ts", "export const root = \"x\";\n"),
    (
        "apps/web/__tests__/serve.test.ts",
        "import { start } from \"./serve\";\nconsole.log(start);\n",
    ),
    ("apps/web/server.js", "export const createServer = 1;\n"),
    (
        "apps/web/src/missing.ts",
        "export const missing = (name: string) => import(`./nothing/${name}.js`);\n",
    ),
    ("apps/web/tsconfig.json", "{}\n"),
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
fn import_patterns_cli_template_import_with_a_fixed_directory_is_not_an_unresolved_import() {
    let repository = repository();

    let run = soll(repository.path(), "apps/web/src/views/a.js");

    let errors = unresolved_imports(&run);
    assert!(
        errors.iter().all(|message| !message.contains("views")),
        "{errors:?}"
    );
}

#[test]
fn import_patterns_cli_change_to_a_matching_file_selects_the_importing_test() {
    assert!(selects(
        "apps/web/src/views/a.js",
        "apps/web/src/loader.test.ts"
    ));
    assert!(selects(
        "apps/web/src/views/b.js",
        "apps/web/src/loader.test.ts"
    ));
}

#[test]
fn import_patterns_cli_parent_directory_pattern_with_a_query_suffix_selects_the_importing_test() {
    assert!(selects(
        "apps/web/src/views/a.js",
        "apps/web/src/nested/deep.test.ts"
    ));
}

#[test]
fn import_patterns_cli_change_to_a_file_outside_the_pattern_does_not_select_the_importing_test() {
    assert!(!selects(
        "apps/web/src/outside.js",
        "apps/web/src/loader.test.ts"
    ));
    assert!(!selects(
        "apps/web/src/outside.js",
        "apps/web/src/nested/deep.test.ts"
    ));
}

#[test]
fn import_patterns_cli_resolve_of_a_fixed_file_name_selects_the_importing_test() {
    let repository = repository();

    let run = soll(repository.path(), "apps/web/server.js");

    let errors = unresolved_imports(&run);
    assert!(
        errors.iter().all(|message| !message.contains("server.js")),
        "{errors:?}"
    );
    assert!(
        run.files().contains(&"apps/web/__tests__/serve.test.ts"),
        "{:?}",
        run.files()
    );
}

#[test]
fn import_patterns_cli_control_test_without_the_import_is_not_selected() {
    assert!(!selects(
        "apps/web/src/views/a.js",
        "apps/web/src/control.test.ts"
    ));
    assert!(!selects(
        "apps/web/server.js",
        "apps/web/src/control.test.ts"
    ));
}

#[test]
fn import_patterns_cli_pattern_without_a_matching_file_stays_an_error() {
    let repository = repository();

    let run = soll(repository.path(), "apps/web/src/views/a.js");

    let errors = unresolved_imports(&run);
    assert!(
        errors.iter().any(|message| message.contains("./nothing/")),
        "{errors:?}"
    );
    assert_eq!(run.exit_code, Some(1));
}
