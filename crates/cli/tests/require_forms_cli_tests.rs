use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const CONSUMER_JS: &str = "src/consumer.test.js";
const SHADOW_JS: &str = "src/shadow.test.js";
const OPEN_JS: &str = "src/open.test.js";
const SHADOW_ONLY_JS: &str = "src/shadow_only.test.js";

const CONSUMER_SOURCE: &str = r#"const plain = require("./plain");
const template = require(`./template`);
const wrapped = require(("./wrapped"));
module.exports = { plain, template, wrapped };
"#;

const SHADOW_SOURCE: &str = r#"function load(require, name) {
  return require(name);
}
const arrow = (require) => require(`./x/${require}`);
function local(name) {
  const require = (id) => id;
  return require(name);
}
function real(name) {
  return require(name);
}
module.exports = { load, arrow, local, real };
"#;

const SHADOW_ONLY_SOURCE: &str = r#"function load(require, name) {
  return require(name);
}
const arrow = (require) => require(`./x/${require}`);
function local(name) {
  const require = (id) => id;
  return require(name);
}
module.exports = { load, arrow, local };
"#;

const OPEN_SOURCE: &str = r#"const name = process.env.TARGET;
const args = [name];
require(...args);
require.resolve(name);
createRequire(import.meta.url)(name);
module.require(name);
"#;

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

const PACKAGE_JSON: (&str, &str) = ("package.json", r#"{ "name": "acme-app", "private": true }"#);

fn synthetic_repository() -> TempDir {
    repository_of(&[
        PACKAGE_JSON,
        (CONSUMER_JS, CONSUMER_SOURCE),
        (SHADOW_JS, SHADOW_SOURCE),
        (OPEN_JS, OPEN_SOURCE),
        ("src/plain.js", "module.exports = 1;\n"),
        ("src/template.js", "module.exports = 2;\n"),
        ("src/wrapped.js", "module.exports = 3;\n"),
    ])
}

fn repository_of(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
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

struct SollRun {
    exit_code: Option<i32>,
    envelope: Value,
}

impl SollRun {
    fn errors_in(&self, file: &str) -> Vec<String> {
        let mut errors: Vec<String> = self.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
            .iter()
            .filter(|error| error["file"] == file)
            .map(|error| {
                format!(
                    "{}:{}:{} {}",
                    error["file"].as_str().unwrap_or("-"),
                    error["line"],
                    error["column"],
                    error["message"].as_str().unwrap_or("-")
                )
            })
            .collect();
        errors.sort_unstable();
        errors
    }

    fn resolved_targets(&self, from: &str) -> Vec<String> {
        let mut targets: Vec<String> = self.envelope["data"]["edges"]
            .as_array()
            .expect("the data has edges")
            .iter()
            .filter(|edge| edge["from"] == from && edge["kind"] == "Dynamic")
            .filter_map(|edge| edge["to"].as_str().map(str::to_owned))
            .collect();
        targets.sort();
        targets
    }
}

fn soll(repository: &Path, args: &[&str]) -> SollRun {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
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

fn diagnostic(site: &str, call: &str, file: &str) -> String {
    format!(
        "{file}:{site} cannot resolve '{call}' from '{file}': the specifier is not a string literal"
    )
}

#[test]
fn a_require_of_a_template_without_parts_or_in_parentheses_has_an_edge_next_to_the_literal() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", CONSUMER_JS]);

    assert_eq!(
        run.resolved_targets(CONSUMER_JS),
        vec!["src/plain.js", "src/template.js", "src/wrapped.js"]
    );
    assert_eq!(run.errors_in(CONSUMER_JS), Vec::<String>::new());
}

#[test]
fn a_change_of_a_file_that_a_template_or_parenthesised_require_names_selects_the_requirer() {
    let repository = synthetic_repository();

    for changed in ["src/plain.js", "src/template.js", "src/wrapped.js"] {
        let run = soll(repository.path(), &["affected", "--changed", changed]);
        let files: Vec<&str> = run.envelope["data"]["files"]
            .as_array()
            .expect("the data has files")
            .iter()
            .filter_map(|entry| entry["path"].as_str())
            .collect();

        assert!(files.contains(&CONSUMER_JS), "{changed}: {files:?}");
    }
}

#[test]
fn a_function_with_its_own_require_gives_no_diagnostic_and_strict_exits_0() {
    let repository = repository_of(&[PACKAGE_JSON, (SHADOW_ONLY_JS, SHADOW_ONLY_SOURCE)]);

    let run = soll(
        repository.path(),
        &["affected", "--changed", SHADOW_ONLY_JS, "--strict"],
    );

    assert_eq!(run.errors_in(SHADOW_ONLY_JS), Vec::<String>::new());
    assert_eq!(run.exit_code, Some(0));
}

#[test]
fn the_global_require_of_a_file_with_a_shadowing_function_still_gives_a_diagnostic() {
    let repository = synthetic_repository();

    let run = soll(
        repository.path(),
        &["affected", "--changed", SHADOW_JS, "--strict"],
    );

    assert_eq!(
        run.errors_in(SHADOW_JS),
        vec![diagnostic("10:10", "require(name)", SHADOW_JS)]
    );
    assert_eq!(run.exit_code, Some(1));
}

#[test]
fn each_open_form_of_require_gives_a_diagnostic() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", OPEN_JS]);

    assert_eq!(
        run.errors_in(OPEN_JS),
        vec![
            diagnostic("3:1", "require(...args)", OPEN_JS),
            diagnostic("4:1", "require.resolve(name)", OPEN_JS),
            diagnostic("5:1", "createRequire(import.meta.url)(name)", OPEN_JS),
            diagnostic("6:1", "module.require(name)", OPEN_JS),
        ]
    );
}
