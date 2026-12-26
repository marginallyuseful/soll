use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const APP_TS: &str = "src/app.ts";
const FILES: [(&str, &str); 9] = [
    (
        "package.json",
        r#"{ "name": "css-fixture", "private": true }"#,
    ),
    (APP_TS, "import './app.css';\nexport const app = 1;\n"),
    (
        "src/app.css",
        "@charset \"utf-8\";\n\
         @import \"./base.css\";\n\
         @import url(theme.css);\n\
         @import url(\"./print.css\") print;\n\
         @import 'vendor/reset.css' layer(base);\n\
         @import \"https://example.invalid/remote.css\";\n\
         body { color: red; }\n",
    ),
    ("src/base.css", "@import \"nested.css\";\n.base {}\n"),
    ("src/nested.css", ".nested {}\n"),
    ("src/theme.css", ".theme {}\n"),
    ("src/print.css", ".print {}\n"),
    ("src/vendor/reset.css", ".reset {}\n"),
    ("src/unused.css", ".unused {}\n"),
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
    for (path, content) in FILES {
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

fn affected_files(repository: &Path, changed: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--changed", changed])
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    let mut files: Vec<String> = envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect();
    files.sort_unstable();
    files
}

#[test]
fn css_import_cli_change_to_an_imported_stylesheet_selects_the_importers() {
    let repository = synthetic_repository();

    for (changed, expected) in [
        ("src/base.css", vec!["src/app.css", APP_TS, "src/base.css"]),
        (
            "src/nested.css",
            vec!["src/app.css", APP_TS, "src/base.css", "src/nested.css"],
        ),
        (
            "src/theme.css",
            vec!["src/app.css", APP_TS, "src/theme.css"],
        ),
        (
            "src/print.css",
            vec!["src/app.css", APP_TS, "src/print.css"],
        ),
        (
            "src/vendor/reset.css",
            vec!["src/app.css", APP_TS, "src/vendor/reset.css"],
        ),
        ("src/unused.css", vec!["src/unused.css"]),
    ] {
        assert_eq!(
            affected_files(repository.path(), changed),
            expected,
            "{changed}"
        );
    }
}
