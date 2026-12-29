use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: &str = ".github/workflows/ci.yml";
const SCRIPTS: usize = 1000;
const NODE_JOBS: usize = 100;

fn workflow(node_command: &str) -> String {
    let mut text = String::from("on: push\njobs:\n  big:\n    runs-on: ubuntu-latest\n");
    text.push_str("    steps:\n      - run: |\n");
    for index in 0..SCRIPTS {
        text.push_str(&format!("          bash s/f{index}.sh\n"));
    }
    for job in 0..NODE_JOBS {
        text.push_str(&format!(
            "  j{job}:\n    runs-on: ubuntu-latest\n    steps:\n      - run: {node_command}\n"
        ));
    }
    text
}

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

fn repository(node_command: &str) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let write = |path: &str, content: &str| {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    };
    write(WORKFLOW, &workflow(node_command));
    write("app/package.json", "{\"main\":\"i.js\"}\n");
    write("app/i.js", "console.log(1);\n");
    for index in 0..SCRIPTS {
        write(&format!("s/f{index}.sh"), "echo x\n");
    }
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "-q", "-m", "synthetic fixture"],
    );
    repository
}

fn run(repository: &Path, changed: &[String], task: &[&str]) -> (Vec<String>, Duration) {
    let started = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed"])
        .args(changed)
        .args(task)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    let elapsed = started.elapsed();
    assert_eq!(output.status.code(), Some(0), "task {task:?}");
    let envelope: Value = serde_json::from_slice(&output.stdout).expect("a JSON envelope");
    let jobs = envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .find(|file| file["path"] == WORKFLOW)
        .and_then(|file| file["annotations"].get("gha.affected_jobs"))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    (jobs, elapsed)
}

fn scripts() -> Vec<String> {
    (0..SCRIPTS).map(|index| format!("s/f{index}.sh")).collect()
}

#[test]
fn the_cost_of_node_jobs_does_not_grow_with_the_number_of_edges() {
    let with_node = repository("node app");
    let without_node = repository("echo app");
    let mut slow = Vec::new();
    for task in [&["--task", "test"][..], &[]] {
        let (jobs, node_time) = run(with_node.path(), &scripts(), task);
        assert_eq!(jobs, vec!["big".to_string()], "task {task:?}");
        let (jobs, base_time) = run(without_node.path(), &scripts(), task);
        assert_eq!(jobs, vec!["big".to_string()], "task {task:?}");
        if node_time > base_time * 3 + Duration::from_millis(1500) {
            slow.push(format!(
                "task {task:?}: {node_time:?} with node jobs, {base_time:?} without"
            ));
        }
    }
    assert!(slow.is_empty(), "{slow:?}");
}

#[test]
fn a_change_of_the_main_file_selects_every_node_job() {
    let repository = repository("node app");
    let mut expected: Vec<String> = (0..NODE_JOBS).map(|job| format!("j{job}")).collect();
    expected.sort();
    for task in [&["--task", "test"][..], &[]] {
        let (jobs, _) = run(repository.path(), &["app/i.js".to_string()], task);
        assert_eq!(jobs, expected, "task {task:?}");
    }
}
