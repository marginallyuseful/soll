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
    let inspect = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["inspect", "--no-cache", test])
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home.join("cache"))
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    assert!(
        cold.contains(test),
        "cold run: {cold:?} inspect: {}",
        String::from_utf8_lossy(&inspect.stdout)
    );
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
