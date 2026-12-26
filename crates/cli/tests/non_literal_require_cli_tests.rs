use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const LOADER_JS: &str = "src/loader.test.js";
const LITERAL_JS: &str = "src/literal.js";

const LOADER_SOURCE: &str = r#"const fixed = require("./literal");

function load(name) {
  return require(name);
}

const locale = (name) => require(`./locales/${name}`);
module.exports = { fixed, load, locale, joined: require("./" + process.env.TARGET) };
"#;

const LOADER_ERRORS: [&str; 3] = [
    "src/loader.test.js:4:10 cannot resolve 'require(name)' from \
     'src/loader.test.js': the specifier is not a string literal",
    "src/loader.test.js:7:26 cannot resolve 'require(`./locales/${name}`)' from \
     'src/loader.test.js': the specifier is not a string literal",
    "src/loader.test.js:8:49 cannot resolve 'require(\"./\" + process.env.TARGET)' from \
     'src/loader.test.js': the specifier is not a string literal",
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

fn synthetic_repository() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let files = [
        ("package.json", r#"{ "name": "acme-app", "private": true }"#),
        (LOADER_JS, LOADER_SOURCE),
        (LITERAL_JS, "module.exports = 1;\n"),
        ("src/locales/en.js", "module.exports = {};\n"),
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

struct SollRun {
    exit_code: Option<i32>,
    envelope: Value,
}

impl SollRun {
    fn errors(&self) -> Vec<String> {
        let mut errors: Vec<String> = self.envelope["errors"]
            .as_array()
            .expect("the envelope has errors")
            .iter()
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

    fn files(&self) -> Vec<&str> {
        self.envelope["data"]["files"]
            .as_array()
            .expect("the data has files")
            .iter()
            .filter_map(|entry| entry["path"].as_str())
            .collect()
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

#[test]
fn non_literal_require_gives_a_diagnostic_cold_and_warm() {
    let repository = synthetic_repository();
    let strict = ["affected", "--changed", LOADER_JS, "--strict"];

    let cold = soll(repository.path(), &strict);
    let warm = soll(repository.path(), &strict);

    assert_eq!(cold.errors(), LOADER_ERRORS);
    assert_eq!(cold.exit_code, Some(1));
    assert_eq!(warm.errors(), LOADER_ERRORS);
    assert_eq!(warm.exit_code, Some(1));
}

#[test]
fn non_literal_require_inspect_reports_each_site() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["inspect", LOADER_JS]);

    assert_eq!(run.errors(), LOADER_ERRORS);
}

#[test]
fn non_literal_require_keeps_the_literal_require_edge() {
    let repository = synthetic_repository();

    let run = soll(repository.path(), &["affected", "--changed", LITERAL_JS]);

    assert!(run.files().contains(&LOADER_JS), "{:?}", run.files());
}
