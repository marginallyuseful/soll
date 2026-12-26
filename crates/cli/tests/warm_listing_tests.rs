use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "Fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .output()
        .expect("git runs");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn write_file(root: &Path, relative: &str, content: &str) {
    let path = root.join(relative);
    std::fs::create_dir_all(path.parent().expect("a parent directory")).expect("directories");
    std::fs::write(path, content).expect("a fixture file");
}

fn fixture() -> TempDir {
    let dir = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let root = dir.path();
    write_file(root, "src/a.ts", "export const a = 1;\n");
    write_file(
        root,
        "test/a.test.ts",
        "import { a } from \"../src/a.js\";\nconsole.log(a);\n",
    );
    write_file(
        root,
        "test/u.test.ts",
        "import { u } from \"../src/u.js\";\nconsole.log(u);\n",
    );
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "fixture"]);
    write_file(root, "src/u.ts", "export const u = 1;\n");
    dir
}

fn run(root: &Path, task: Option<&str>, args: &[&str]) -> (Vec<String>, Vec<String>) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.arg("affected");
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    command.args(args).current_dir(root);
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    let output = command.output().expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("no JSON envelope: {error}: {stdout}"));
    let mut files: Vec<String> = envelope["data"]["files"]
        .as_array()
        .map(|files| {
            files
                .iter()
                .filter_map(|file| file["path"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let mut codes: Vec<String> = envelope["errors"]
        .as_array()
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| error["code"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    codes.sort();
    (files, codes)
}

#[test]
fn a_warm_run_after_a_run_with_untracked_files_selects_what_a_cold_run_selects() {
    for task in [Some("test"), None] {
        let dir = fixture();
        let root = dir.path();
        let (listed, _) = run(root, task, &["--include-untracked"]);
        assert!(listed.contains(&"test/u.test.ts".to_string()), "{listed:?}");
        let cold = run(root, task, &["--changed", "src/u.ts", "--no-cache"]);
        for attempt in 1..=2 {
            let warm = run(root, task, &["--changed", "src/u.ts"]);
            assert_eq!(warm, cold, "task {task:?}, warm run {attempt}");
        }
    }
}
