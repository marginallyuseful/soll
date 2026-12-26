use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const TASKS: [&[&str]; 2] = [&["--task", "test"], &[]];

fn workflow(run: &str, directory: Option<&str>) -> String {
    let mut text = String::from("on: push\njobs:\n  step:\n    runs-on: ubuntu-latest\n");
    text.push_str("    steps:\n      - run: |\n");
    for line in run.lines() {
        text.push_str(&format!("          {line}\n"));
    }
    if let Some(directory) = directory {
        text.push_str(&format!("        working-directory: {directory}\n"));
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

fn repository(files: &[(&str, &str)]) -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in files {
        let file = repository.path().join(path);
        std::fs::create_dir_all(file.parent().expect("a parent directory")).expect("directories");
        std::fs::write(file, content).expect("a fixture file");
    }
    git(repository.path(), &["init", "-q"]);
    git(repository.path(), &["add", "--all"]);
    git(
        repository.path(),
        &["commit", "-q", "-m", "synthetic fixture"],
    );
    repository
}

struct Outcome {
    selected: bool,
    jobs: Vec<String>,
    warnings: Vec<String>,
}

fn run_soll(repository: &Path, changed: &str, task: &[&str]) -> Outcome {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--no-cache", "--changed", changed])
        .args(task)
        .current_dir(repository)
        .output()
        .expect("soll runs");
    assert_eq!(output.status.code(), Some(0), "task {task:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope: Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("soll printed no JSON envelope: {error}: {stdout}"));
    assert_eq!(envelope["ok"], true);
    let entry = envelope["data"]["files"]
        .as_array()
        .expect("the data has files")
        .iter()
        .find(|file| file["path"] == WORKFLOW);
    let strings = |value: Option<&Value>| -> Vec<String> {
        value
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    Outcome {
        selected: entry.is_some(),
        jobs: strings(entry.and_then(|file| file["annotations"].get("gha.affected_jobs"))),
        warnings: envelope["warnings"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|warning| warning["message"].as_str())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn outcomes(files: &[(&str, &str)], changed: &str) -> Vec<Outcome> {
    let repository = repository(files);
    TASKS
        .iter()
        .map(|task| run_soll(repository.path(), changed, task))
        .collect()
}

fn assert_no_warning(run: &str, directory: Option<&str>, others: &[(&str, &str)]) {
    let text = workflow(run, directory);
    let mut files = vec![(WORKFLOW, text.as_str())];
    files.extend_from_slice(others);
    for outcome in outcomes(&files, others[0].0) {
        assert!(outcome.warnings.is_empty(), "{run}: {:?}", outcome.warnings);
    }
}

fn assert_selects(run: &str, others: &[(&str, &str)], changed: &str, expected: bool) {
    let text = workflow(run, None);
    let mut files = vec![(WORKFLOW, text.as_str())];
    files.extend_from_slice(others);
    for outcome in outcomes(&files, changed) {
        assert_eq!(outcome.selected, expected, "{run}: changed {changed}");
        let jobs: Vec<String> = if expected {
            vec!["step".into()]
        } else {
            Vec::new()
        };
        assert_eq!(outcome.jobs, jobs, "{run}: changed {changed}");
    }
}

#[test]
fn the_value_of_the_o_option_of_a_shell_is_not_a_script() {
    for run in [
        "bash -o pipefail scripts/t.sh",
        "bash -euo pipefail scripts/t.sh",
        "sh -eo pipefail scripts/t.sh",
    ] {
        assert_no_warning(run, None, &[("scripts/t.sh", "exit 0\n")]);
        assert_selects(run, &[("scripts/t.sh", "exit 0\n")], "scripts/t.sh", true);
    }
}

#[test]
fn a_missing_script_after_the_o_option_still_warns() {
    let text = workflow("bash -euo pipefail scripts/absent.sh", None);
    let files = [(WORKFLOW, text.as_str()), ("scripts/t.sh", "exit 0\n")];
    for outcome in outcomes(&files, "scripts/t.sh") {
        assert_eq!(outcome.warnings.len(), 1, "{:?}", outcome.warnings);
        assert!(outcome.warnings[0].contains("scripts/absent.sh"));
    }
}

#[test]
fn node_with_a_folder_runs_the_index_file() {
    let others = [("scripts/index.js", "export {};\n")];
    assert_no_warning("node scripts", None, &others);
    assert_selects("node scripts", &others, "scripts/index.js", true);
}

#[test]
fn node_without_an_extension_runs_the_file_with_the_extension() {
    let others = [("scripts/gen.js", "export {};\n")];
    assert_no_warning("node scripts/gen", None, &others);
    assert_selects("node scripts/gen", &others, "scripts/gen.js", true);
}

#[test]
fn the_literal_path_comes_before_the_extension() {
    let others = [
        ("scripts/gen", "console.log(1);\n"),
        ("scripts/gen.js", "export {};\n"),
    ];
    assert_selects("node scripts/gen", &others, "scripts/gen", true);
    assert_selects("node scripts/gen", &others, "scripts/gen.js", false);
}

#[test]
fn the_extension_comes_before_the_folder_index() {
    let others = [
        ("scripts/gen.js", "export {};\n"),
        ("scripts/gen/index.js", "export {};\n"),
    ];
    assert_selects("node scripts/gen", &others, "scripts/gen.js", true);
    assert_selects("node scripts/gen", &others, "scripts/gen/index.js", false);
}

#[test]
fn a_shell_script_without_an_extension_does_not_get_the_node_candidates() {
    let others = [("scripts/gen.js", "export {};\n")];
    assert_selects("bash scripts/gen", &others, "scripts/gen.js", false);
}

#[test]
fn the_value_of_the_require_option_is_not_the_script() {
    let others = [
        ("x.js", "export {};\n"),
        ("scripts/other.js", "export {};\n"),
    ];
    assert_no_warning("node -r scripts/setup x.js", None, &others);
    assert_selects("node -r scripts/setup x.js", &others, "x.js", true);
    assert_no_warning("node --require scripts/setup x.js", None, &others);
}

#[test]
fn a_missing_script_after_the_require_option_still_warns() {
    let text = workflow("node -r scripts/setup absent.js", None);
    let files = [
        (WORKFLOW, text.as_str()),
        ("x.js", "export {};\n"),
        ("scripts/other.js", "export {};\n"),
    ];
    for outcome in outcomes(&files, "x.js") {
        assert_eq!(outcome.warnings.len(), 1, "{:?}", outcome.warnings);
        assert!(outcome.warnings[0].contains("absent.js"));
    }
}

#[test]
fn the_folder_of_the_test_option_is_not_a_script() {
    let others = [("test/a.test.js", "export {};\n")];
    assert_no_warning("node --test test", None, &others);
}

#[test]
fn a_matrix_directory_gives_no_warning_for_a_file_of_a_package_folder() {
    let others = [("packages/app/build.sh", "exit 0\n")];
    assert_no_warning("./build.sh", Some("${{ matrix.dir }}"), &others);
}

#[test]
fn a_matrix_directory_still_links_a_file_of_the_root() {
    let text = workflow("./build.sh", Some("${{ matrix.dir }}"));
    let files = [(WORKFLOW, text.as_str()), ("build.sh", "exit 0\n")];
    for outcome in outcomes(&files, "build.sh") {
        assert!(outcome.selected);
    }
}

#[test]
fn a_candidate_does_not_replace_the_literal_edge_of_main() {
    let others = [
        ("scripts/gen.js", "export {};\n"),
        ("scripts/gen.js.js", "export {};\n"),
    ];
    assert_selects("node scripts/gen.js", &others, "scripts/gen.js", true);
    assert_selects("node scripts/gen.js", &others, "scripts/gen.js.js", false);
}
