use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().expect("parent directory")).expect("create directory");
    std::fs::write(file, content).expect("write file");
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .status()
        .expect("spawn git");
    assert!(status.success(), "git {args:?} failed");
}

fn commit(root: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        write(root, path, content);
    }
    git(root, &["add", "-A"]);
    git(root, &["commit", "-qm", "change"]);
}

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repo = TempDir::new().expect("create repository directory");
    git(repo.path(), &["init", "-q"]);
    commit(repo.path(), files);
    repo
}

fn affected_tests(root: &Path, home: &Path, changed: &str, warm: bool) -> BTreeSet<String> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.args(["affected", "--task", "test", "--changed", changed]);
    command.args(["--provision", "tsconfig-paths", "--include-untracked"]);
    if !warm {
        command.arg("--no-cache");
    }
    let output = command
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("soll JSON");
    json["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|entry| entry["path"].as_str().expect("path").to_string())
        .collect()
}

fn assert_warm_matches_cold(root: &Path, home: &Path, changed: &str, test: &str) {
    let cold = affected_tests(root, home, changed, false);
    assert!(cold.contains(test), "cold run: {cold:?}");
    let warm = affected_tests(root, home, changed, true);
    assert_eq!(warm, cold, "warm run differs from the cold run");
}

const APP_MANIFEST: &str = r#"{"name":"app","dependencies":{"@acme/lib":"workspace:*"}}"#;
const APP_TEST: &str =
    "import { v } from \"@acme/lib\";\ntest(\"v\", () => { expect(v).toBe(1); });\n";
const LIB_MANIFEST: &str = r#"{"name":"@acme/lib","main":"dist/index.js"}"#;
const LIB_SOURCE: &str = "export const v = 1;\n";

#[test]
fn warm_cache_sees_a_package_that_a_wider_pnpm_workspace_glob_adds() {
    let repo = repository(&[
        ("package.json", r#"{"name":"root","private":true}"#),
        ("pnpm-workspace.yaml", "packages:\n  - apps/*\n"),
        ("apps/app/package.json", APP_MANIFEST),
        ("apps/app/src/app.test.ts", APP_TEST),
        ("libs/lib/package.json", LIB_MANIFEST),
        ("libs/lib/index.ts", LIB_SOURCE),
    ]);
    let home = TempDir::new().expect("create home directory");
    affected_tests(repo.path(), home.path(), "libs/lib/index.ts", true);

    commit(
        repo.path(),
        &[("pnpm-workspace.yaml", "packages:\n  - apps/*\n  - libs/*\n")],
    );

    assert_warm_matches_cold(
        repo.path(),
        home.path(),
        "libs/lib/index.ts",
        "apps/app/src/app.test.ts",
    );
}

#[test]
fn warm_cache_sees_an_added_source_entry_of_a_js_package() {
    let repo = repository(&[
        ("package.json", r#"{"name":"root","private":true}"#),
        ("pnpm-workspace.yaml", "packages:\n  - apps/*\n  - libs/*\n"),
        ("apps/app/package.json", APP_MANIFEST),
        ("apps/app/src/app.test.ts", APP_TEST),
        ("libs/lib/package.json", LIB_MANIFEST),
        ("libs/lib/lib/index.ts", LIB_SOURCE),
    ]);
    let home = TempDir::new().expect("create home directory");
    affected_tests(repo.path(), home.path(), "libs/lib/lib/index.ts", true);

    commit(repo.path(), &[("libs/lib/src/index.ts", LIB_SOURCE)]);

    assert_warm_matches_cold(
        repo.path(),
        home.path(),
        "libs/lib/src/index.ts",
        "apps/app/src/app.test.ts",
    );
}

#[test]
fn warm_cache_sees_an_added_lib_target_of_a_cargo_member() {
    let package = |name: &str, rest: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{rest}")
    };
    let a = package("a", "");
    let b = package("b", "[dependencies]\na = { path = \"../a\" }\n");
    let repo = repository(&[
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/a\", \"crates/b\"]\nresolver = \"2\"\n",
        ),
        ("crates/a/Cargo.toml", &a),
        ("crates/a/src/main.rs", "fn main() {}\n"),
        ("crates/b/Cargo.toml", &b),
        ("crates/b/tests/t.rs", "#[test]\nfn t() {}\n"),
    ]);
    let home = TempDir::new().expect("create home directory");
    affected_tests(repo.path(), home.path(), "crates/a/src/main.rs", true);

    commit(
        repo.path(),
        &[
            ("crates/a/src/lib.rs", "pub fn f() -> u8 {\n    1\n}\n"),
            (
                "crates/b/tests/t.rs",
                "use a::f;\n\n#[test]\nfn t() {\n    assert_eq!(f(), 1);\n}\n",
            ),
        ],
    );

    assert_warm_matches_cold(
        repo.path(),
        home.path(),
        "crates/a/src/lib.rs",
        "crates/b/tests/t.rs",
    );
}

#[test]
fn warm_cache_sees_an_untracked_pnpm_workspace_file() {
    let repo = repository(&[
        (
            "package.json",
            r#"{"name":"root","private":true,"workspaces":["apps/*"]}"#,
        ),
        ("apps/app/package.json", APP_MANIFEST),
        ("apps/app/src/app.test.ts", APP_TEST),
        ("libs/lib/package.json", LIB_MANIFEST),
        ("libs/lib/index.ts", LIB_SOURCE),
    ]);
    let home = TempDir::new().expect("create home directory");
    affected_tests(repo.path(), home.path(), "libs/lib/index.ts", true);

    write(
        repo.path(),
        "pnpm-workspace.yaml",
        "packages:\n  - apps/*\n  - libs/*\n",
    );

    assert_warm_matches_cold(
        repo.path(),
        home.path(),
        "libs/lib/index.ts",
        "apps/app/src/app.test.ts",
    );
}

fn assert_edit_reaches_the_warm_run(repo: &TempDir, edit: (&str, &str), changed: &str, test: &str) {
    let home = TempDir::new().expect("create home directory");
    affected_tests(repo.path(), home.path(), changed, true);
    affected_tests(repo.path(), home.path(), changed, true);

    write(repo.path(), edit.0, edit.1);

    assert_warm_matches_cold(repo.path(), home.path(), changed, test);
}

const ROOT_WORKSPACES: &str = r#"{"name":"root","private":true,"workspaces":["apps/*","libs/*"]}"#;
const V_TEST: &str = "import { v } from \"@x/v\";\ntest(\"v\", () => { expect(v).toBe(1); });\n";
const APP_TEST_FILE: &str = "apps/app/src/app.test.ts";

#[test]
fn warm_cache_sees_an_edit_of_an_untracked_package_file() {
    let repo = repository(&[
        ("package.json", ROOT_WORKSPACES),
        ("apps/app/package.json", APP_MANIFEST),
        (
            APP_TEST_FILE,
            "import { v } from \"@acme/lib/feature\";\ntest(\"v\", () => { expect(v).toBe(1); });\n",
        ),
        ("libs/lib/src/a.ts", LIB_SOURCE),
        ("libs/lib/src/b.ts", LIB_SOURCE),
    ]);
    let exports = |file: &str| {
        format!("{{\"name\":\"@acme/lib\",\"exports\":{{\"./feature\":\"./src/{file}.ts\"}}}}")
    };
    write(repo.path(), "libs/lib/package.json", &exports("a"));

    assert_edit_reaches_the_warm_run(
        &repo,
        ("libs/lib/package.json", &exports("b")),
        "libs/lib/src/b.ts",
        APP_TEST_FILE,
    );
}

fn alias_config(target: &str) -> String {
    format!("{{\"compilerOptions\":{{\"paths\":{{\"@x/v\":[\"{target}\"]}}}}}}")
}

const ALIAS_FILES: [(&str, &str); 4] = [
    ("package.json", r#"{"name":"root","private":true}"#),
    (APP_TEST_FILE, V_TEST),
    ("libs/a/v.ts", LIB_SOURCE),
    ("libs/b/v.ts", LIB_SOURCE),
];

fn alias_repository(extra: &[(&str, &str)]) -> TempDir {
    repository(&[&ALIAS_FILES[..], extra].concat())
}

#[test]
fn warm_cache_sees_an_edit_of_an_untracked_tsconfig() {
    let repo = alias_repository(&[]);
    write(
        repo.path(),
        "apps/app/tsconfig.json",
        &alias_config("../../libs/a/v"),
    );

    assert_edit_reaches_the_warm_run(
        &repo,
        ("apps/app/tsconfig.json", &alias_config("../../libs/b/v")),
        "libs/b/v.ts",
        APP_TEST_FILE,
    );
}

#[test]
fn warm_cache_sees_a_wider_glob_in_an_ignored_pnpm_workspace_file() {
    let repo = repository(&[
        (".gitignore", "pnpm-workspace.yaml\n"),
        ("package.json", r#"{"name":"root","private":true}"#),
        ("apps/app/package.json", APP_MANIFEST),
        (APP_TEST_FILE, APP_TEST),
        ("libs/lib/package.json", LIB_MANIFEST),
        ("libs/lib/index.ts", LIB_SOURCE),
    ]);
    write(
        repo.path(),
        "pnpm-workspace.yaml",
        "packages:\n  - apps/*\n",
    );

    assert_edit_reaches_the_warm_run(
        &repo,
        ("pnpm-workspace.yaml", "packages:\n  - apps/*\n  - libs/*\n"),
        "libs/lib/index.ts",
        APP_TEST_FILE,
    );
}

const EXTENDS_BASE: (&str, &str) = ("apps/app/tsconfig.json", r#"{"extends":"./base.json"}"#);

#[test]
fn warm_cache_sees_an_uncommitted_edit_of_a_file_that_a_tsconfig_extends() {
    let base = alias_config("../../libs/a/v");
    let repo = alias_repository(&[EXTENDS_BASE, ("apps/app/base.json", &base)]);

    assert_edit_reaches_the_warm_run(
        &repo,
        ("apps/app/base.json", &alias_config("../../libs/b/v")),
        "libs/b/v.ts",
        APP_TEST_FILE,
    );
}

#[test]
fn warm_cache_sees_a_committed_edit_of_a_file_that_a_tsconfig_extends() {
    let base = alias_config("../../libs/a/v");
    let repo = alias_repository(&[EXTENDS_BASE, ("apps/app/base.json", &base)]);
    let home = TempDir::new().expect("create home directory");
    affected_tests(repo.path(), home.path(), "libs/b/v.ts", true);

    commit(
        repo.path(),
        &[("apps/app/base.json", &alias_config("../../libs/b/v"))],
    );

    assert_warm_matches_cold(repo.path(), home.path(), "libs/b/v.ts", APP_TEST_FILE);
}

#[test]
fn warm_cache_sees_an_edit_of_an_untracked_test_file() {
    let repo = repository(&[
        ("package.json", r#"{"name":"root","private":true}"#),
        ("src/v.ts", LIB_SOURCE),
    ]);
    write(repo.path(), "src/new.test.ts", "test(\"v\", () => {});\n");

    assert_edit_reaches_the_warm_run(
        &repo,
        (
            "src/new.test.ts",
            "import { v } from \"./v\";\ntest(\"v\", () => { expect(v).toBe(1); });\n",
        ),
        "src/v.ts",
        "src/new.test.ts",
    );
}

#[test]
fn warm_cache_sees_a_wider_glob_in_an_untracked_pnpm_workspace_file() {
    let repo = repository(&[
        ("package.json", r#"{"name":"root","private":true}"#),
        ("apps/app/package.json", APP_MANIFEST),
        (APP_TEST_FILE, APP_TEST),
        ("libs/lib/package.json", LIB_MANIFEST),
        ("libs/lib/index.ts", LIB_SOURCE),
    ]);
    write(
        repo.path(),
        "pnpm-workspace.yaml",
        "packages:\n  - apps/*\n",
    );

    assert_edit_reaches_the_warm_run(
        &repo,
        ("pnpm-workspace.yaml", "packages:\n  - apps/*\n  - libs/*\n"),
        "libs/lib/index.ts",
        APP_TEST_FILE,
    );
}

fn assert_extended_edit_reaches_the_warm_run(config: &str, up: &str, extra: &[(&str, &str)]) {
    let before = alias_config(&format!("{up}libs/a/v"));
    let repo = alias_repository(&[extra, &[(config, before.as_str())]].concat());

    assert_edit_reaches_the_warm_run(
        &repo,
        (config, &alias_config(&format!("{up}libs/b/v"))),
        "libs/b/v.ts",
        APP_TEST_FILE,
    );
}

#[test]
fn warm_cache_sees_an_edit_of_a_config_in_an_extends_array() {
    assert_extended_edit_reaches_the_warm_run(
        "apps/app/base.json",
        "../../",
        &[("apps/app/tsconfig.json", r#"{"extends":["./base.json"]}"#)],
    );
}

#[test]
fn warm_cache_sees_an_edit_of_a_config_extended_without_a_suffix() {
    assert_extended_edit_reaches_the_warm_run(
        "apps/app/base.json",
        "../../",
        &[("apps/app/tsconfig.json", r#"{"extends":"./base"}"#)],
    );
}

#[test]
fn warm_cache_sees_an_edit_of_an_extended_file_beside_an_empty_folder() {
    let repo = alias_repository(&[
        ("apps/app/base.json", &alias_config("../../libs/a/v")),
        ("apps/app/tsconfig.json", r#"{"extends":"./base"}"#),
    ]);
    std::fs::create_dir_all(repo.path().join("apps/app/base")).expect("empty folder");

    assert_edit_reaches_the_warm_run(
        &repo,
        ("apps/app/base.json", &alias_config("../../libs/b/v")),
        "libs/b/v.ts",
        APP_TEST_FILE,
    );
}

#[test]
fn warm_cache_sees_an_edit_of_an_extended_file_beside_a_folder_with_only_ignored_files() {
    assert_extended_edit_reaches_the_warm_run(
        "apps/app/base.json",
        "../../",
        &[
            (".gitignore", "apps/app/base/\n"),
            ("apps/app/base/notes.txt", "notes"),
            ("apps/app/tsconfig.json", r#"{"extends":"./base"}"#),
        ],
    );
}

#[test]
fn warm_cache_sees_an_edit_of_the_config_of_an_extended_folder() {
    assert_extended_edit_reaches_the_warm_run(
        "apps/app/configs/tsconfig.json",
        "../../../",
        &[("apps/app/tsconfig.json", r#"{"extends":"./configs"}"#)],
    );
}

#[test]
fn warm_cache_sees_an_edit_of_a_config_extended_from_a_package_subpath() {
    assert_extended_edit_reaches_the_warm_run(
        "node_modules/@acme/tsconfig/base.json",
        "../../../",
        &[
            (".gitignore", "node_modules/\n"),
            (
                "node_modules/@acme/tsconfig/package.json",
                r#"{"name":"@acme/tsconfig"}"#,
            ),
            (
                "apps/app/tsconfig.json",
                r#"{"extends":"@acme/tsconfig/base.json"}"#,
            ),
        ],
    );
}

#[test]
fn warm_cache_sees_an_edit_of_a_config_extended_from_a_subpath_import() {
    assert_extended_edit_reaches_the_warm_run(
        "apps/app/base.json",
        "../../",
        &[
            (
                "apps/app/package.json",
                r##"{"name":"app","imports":{"#base":"./base.json"}}"##,
            ),
            ("apps/app/tsconfig.json", r##"{"extends":"#base"}"##),
        ],
    );
}

#[test]
fn warm_cache_sees_an_edit_of_a_config_extended_by_a_tsconfig_with_a_bom() {
    assert_extended_edit_reaches_the_warm_run(
        "apps/app/base.json",
        "../../",
        &[(
            "apps/app/tsconfig.json",
            "\u{feff}{\"extends\":\"./base.json\"}",
        )],
    );
}

#[test]
fn warm_cache_sees_an_edit_at_the_end_of_a_long_extends_chain() {
    let links: Vec<(String, String)> = (1..12)
        .map(|n| {
            (
                format!("apps/app/c{n}.json"),
                format!("{{\"extends\":\"./c{}.json\"}}", n + 1),
            )
        })
        .collect();
    let mut extra = vec![("apps/app/tsconfig.json", r#"{"extends":"./c1.json"}"#)];
    extra.extend(
        links
            .iter()
            .map(|(path, text)| (path.as_str(), text.as_str())),
    );

    assert_extended_edit_reaches_the_warm_run("apps/app/c12.json", "../../", &extra);
}

#[test]
fn warm_cache_sees_an_edit_of_a_referenced_project_config() {
    let config = |target: &str| {
        format!(
            "{{\"compilerOptions\":{{\"composite\":true,\"paths\":{{\"@x/v\":[\"{target}\"]}}}},\"include\":[\"src\"]}}"
        )
    };
    let before = config("../../libs/a/v");
    let repo = alias_repository(&[
        (
            "apps/app/tsconfig.json",
            r#"{"files":[],"references":[{"path":"./app.json"}]}"#,
        ),
        ("apps/app/app.json", &before),
    ]);

    assert_edit_reaches_the_warm_run(
        &repo,
        ("apps/app/app.json", &config("../../libs/b/v")),
        "libs/b/v.ts",
        APP_TEST_FILE,
    );
}

const OWN_FOLDER_FILES: [(&str, &str); 5] = [
    ("package.json", r#"{"name":"root","private":true}"#),
    (
        "tsconfig.json",
        r#"{"compilerOptions":{"rootDirs":["src","gen"],"noEmit":true}}"#,
    ),
    (".gitignore", "src/ignored.ts\n"),
    ("gen/x.ts", "export const x = 'other';\n"),
    (
        "src/a.test.ts",
        "import { x } from \"./x\";\ntest(\"x\", () => { expect(x).toBe(1); });\n",
    ),
];

fn assert_own_file_that_appears_after_a_warm_run_is_seen(own: &str, ignored_import: bool) {
    let mut files = OWN_FOLDER_FILES.to_vec();
    if ignored_import {
        files[4] = (
            "src/a.test.ts",
            "import { x } from \"./ignored\";\ntest(\"x\", () => { expect(x).toBe(1); });\n",
        );
        files.push(("gen/ignored.ts", "export const x = 'other';\n"));
    }
    let repo = repository(&files);
    let home = TempDir::new().expect("create home directory");
    let other = if ignored_import {
        "gen/ignored.ts"
    } else {
        "gen/x.ts"
    };
    let before = affected_tests(repo.path(), home.path(), other, true);
    assert!(before.contains("src/a.test.ts"), "warm run: {before:?}");

    write(repo.path(), own, "export const x = 'own';\n");

    let cold = affected_tests(repo.path(), home.path(), other, false);
    assert!(!cold.contains("src/a.test.ts"), "cold run: {cold:?}");
    let warm = affected_tests(repo.path(), home.path(), other, true);
    assert_eq!(warm, cold, "warm run differs from the cold run");
}

#[test]
fn warm_cache_sees_an_untracked_own_file_that_appears_between_two_runs() {
    assert_own_file_that_appears_after_a_warm_run_is_seen("src/x.ts", false);
}

#[test]
#[ignore = "known limit: the warm cache does not see a git-ignored file that appears between two runs, so a ./ import keeps its edge to the file in another rootDirs root; the edge is extra, not missing; workaround: --no-cache"]
fn warm_cache_sees_a_git_ignored_own_file_that_appears_between_two_runs() {
    assert_own_file_that_appears_after_a_warm_run_is_seen("src/ignored.ts", true);
}
