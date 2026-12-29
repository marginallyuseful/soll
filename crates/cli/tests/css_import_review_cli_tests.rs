use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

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

fn write_files(repository: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        let file = repository.join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
}

fn synthetic_repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    write_files(repository.path(), files);
    git(repository.path(), &["init", "--quiet"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "--quiet", "-m", "synthetic fixture"],
    );
    repository
}

fn commit_change(repository: &Path, files: &[(&str, &str)]) {
    write_files(repository, files);
    git(repository, &["add", "--all"]);
    git(repository, &["commit", "--quiet", "-m", "change"]);
}

fn run_soll(repository: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"))
}

fn paths(envelope: &Value) -> Vec<String> {
    let mut files: Vec<String> = envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .filter_map(|entry| entry["path"].as_str().map(str::to_owned))
        .collect();
    files.sort_unstable();
    files
}

fn affected_files(repository: &Path, changed: &str) -> Vec<String> {
    paths(&run_soll(repository, &["affected", "--changed", changed]))
}

fn error_messages(envelope: &Value) -> Vec<String> {
    envelope["errors"]
        .as_array()
        .expect("the envelope has errors")
        .iter()
        .map(|error| error["message"].as_str().unwrap_or("-").to_owned())
        .collect()
}

fn lockfile(version: &str) -> String {
    format!(
        r#"{{"name":"demo","lockfileVersion":3,"requires":true,"packages":{{"":{{"name":"demo","dependencies":{{"animate.css":"^4"}}}},"node_modules/animate.css":{{"version":"{version}","resolved":"https://registry.example.invalid/animate.css-{version}.tgz","integrity":"sha512-{version}"}}}}}}"#
    )
}

fn lockfile_bump_selects_the_test(stylesheet: &str, test_file: &str) {
    let manifest =
        r#"{ "name": "demo", "private": true, "dependencies": { "animate.css": "^4" } }"#;
    let first_lock = lockfile("4.0.0");
    let sibling = format!(
        "{}/animate.css",
        stylesheet.rsplit_once('/').expect("a folder").0
    );
    let repository = synthetic_repository(&[
        ("soll.toml", "[plugins]\nvitest = false\n"),
        ("package.json", manifest),
        ("package-lock.json", &first_lock),
        (test_file, "import 'animate.css';\n"),
        (stylesheet, "@import \"animate.css\";\n"),
        (&sibling, ".sibling {}\n"),
    ]);
    commit_change(
        repository.path(),
        &[("package-lock.json", &lockfile("4.1.0"))],
    );

    let run = run_soll(
        repository.path(),
        &[
            "affected",
            "--base",
            "HEAD~1",
            "--task",
            "test",
            "--no-cache",
        ],
    );

    assert!(
        paths(&run).contains(&test_file.to_owned()),
        "{stylesheet} before {test_file}: {:?}",
        paths(&run)
    );
}

#[test]
fn css_import_review_vitest_off_stylesheet_listed_before_the_test_keeps_the_package_edge() {
    lockfile_bump_selects_the_test("src/a.css", "src/m.test.ts");
}

#[test]
fn css_import_review_vitest_off_stylesheet_listed_after_the_test_keeps_the_package_edge() {
    lockfile_bump_selects_the_test("src/m.css", "src/a.test.ts");
}

fn token_edit_selects_the_script(stylesheet: &str) {
    let repository = synthetic_repository(&[
        (
            "soll.toml",
            "[plugins]\nvitest = false\n\n[resolve]\nfile-relative = false\n",
        ),
        (
            "tsconfig.json",
            r#"{"compilerOptions":{"baseUrl":".","paths":{"theme":["tokens/theme.ts"]}}}"#,
        ),
        ("tokens/theme.ts", "export const theme = 1;\n"),
        ("src/m.test.ts", "import 'theme';\n"),
        (stylesheet, "@import \"theme\";\n"),
    ]);
    commit_change(
        repository.path(),
        &[("tokens/theme.ts", "export const theme = 2;\n")],
    );

    let run = run_soll(
        repository.path(),
        &[
            "affected",
            "--base",
            "HEAD~1",
            "--task",
            "test",
            "--no-cache",
        ],
    );

    assert!(
        paths(&run).contains(&"src/m.test.ts".to_owned()),
        "{stylesheet} beside src/m.test.ts: {:?}",
        paths(&run)
    );
}

#[test]
fn css_import_review_file_relative_off_stylesheet_listed_before_the_test_keeps_the_tsconfig_edge() {
    token_edit_selects_the_script("src/a.css");
}

#[test]
fn css_import_review_file_relative_off_stylesheet_listed_after_the_test_keeps_the_tsconfig_edge() {
    token_edit_selects_the_script("src/z.css");
}

#[test]
fn css_import_review_style_only_workspace_package_gives_no_diagnostic() {
    let repository = synthetic_repository(&[
        (
            "package.json",
            r#"{ "name": "demo", "private": true, "workspaces": ["packages/*"] }"#,
        ),
        (
            "packages/exports-style/package.json",
            r#"{ "name": "@demo/exports-style", "exports": { ".": { "style": "./theme.css" } } }"#,
        ),
        ("packages/exports-style/theme.css", ".a {}\n"),
        (
            "packages/style-field/package.json",
            r#"{ "name": "@demo/style-field", "style": "dist/theme.css" }"#,
        ),
        ("packages/style-field/dist/theme.css", ".b {}\n"),
        (
            "packages/app/package.json",
            r#"{ "name": "@demo/app", "private": true }"#,
        ),
        (
            "packages/app/src/app.css",
            "@import \"@demo/exports-style\";\n@import \"@demo/style-field\";\n",
        ),
    ]);

    let run = run_soll(
        repository.path(),
        &["affected", "--changed", "packages/app/src/app.css"],
    );

    assert_eq!(error_messages(&run), Vec::<String>::new());
}

#[test]
fn css_import_review_dot_specifier_links_the_sibling_beside_the_root_file() {
    let repository = synthetic_repository(&[
        ("package.json", r#"{ "name": "demo", "private": true }"#),
        ("src/app.ts", "import './app.css';\n"),
        ("src/app.css", "@import \"./x.css\";\n"),
        ("src/x.css", ".sibling {}\n"),
        ("x.css", ".root {}\n"),
    ]);

    assert_eq!(
        affected_files(repository.path(), "src/x.css"),
        ["src/app.css", "src/app.ts", "src/x.css"]
    );
}

#[test]
fn css_import_review_dot_specifier_keeps_the_root_edge_when_no_sibling_exists() {
    let repository = synthetic_repository(&[
        ("package.json", r#"{ "name": "demo", "private": true }"#),
        ("src/app.ts", "import './app.css';\n"),
        ("src/app.css", "@import \"./x.css\";\n"),
        ("x.css", ".root {}\n"),
    ]);

    assert_eq!(
        affected_files(repository.path(), "x.css"),
        ["src/app.css", "src/app.ts", "x.css"]
    );
}

#[test]
fn css_import_review_forms_that_the_parser_misses_give_an_edge() {
    for (label, css) in [
        (
            "comment before the target",
            "@import /* note */ \"x.css\";\n",
        ),
        ("escaped target", "@import \"\\78.css\";\n"),
        ("escaped keyword", "@\\69mport \"x.css\";\n"),
        ("query", "@import \"x.css?v=1\";\n"),
        (
            "unquoted url with a comment opener",
            ".a { background: url(a/*.png) }\n@import \"x.css\";\n",
        ),
    ] {
        let repository = synthetic_repository(&[
            ("package.json", r#"{ "name": "demo", "private": true }"#),
            ("src/app.ts", "import './app.css';\n"),
            ("src/app.css", css),
            ("src/x.css", ".x {}\n"),
        ]);

        assert_eq!(
            affected_files(repository.path(), "src/x.css"),
            ["src/app.css", "src/app.ts", "src/x.css"],
            "{label}"
        );
    }
}
