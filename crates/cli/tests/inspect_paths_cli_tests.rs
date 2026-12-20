use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn chain_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    let files = [
        (
            "src/e.ts",
            "import { a } from './a';\nexport const e = a;\n",
        ),
        (
            "src/a.ts",
            "import { b } from './b';\nexport const a = b;\n",
        ),
        (
            "src/d.ts",
            "import { b } from './b';\nexport const d = b;\n",
        ),
        (
            "src/b.ts",
            "import { c } from './c';\nexport const b = c;\n",
        ),
        (
            "src/c.ts",
            "import { f } from './f';\nexport const c = f;\n",
        ),
        ("src/f.ts", "export const f = 1;\n"),
    ];
    for (path, content) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

fn inspect(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_soll"))
        .arg("inspect")
        .arg("--no-cache")
        .args(args)
        .current_dir(root)
        .output()
        .expect("run soll")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("utf8 stdout")
}

fn json_node_paths(output: &Output) -> Vec<String> {
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).expect("json stdout");
    let mut paths: Vec<String> = value["data"]["nodes"]
        .as_array()
        .expect("nodes array")
        .iter()
        .map(|n| n["path"].as_str().expect("path").to_string())
        .collect();
    paths.sort();
    paths
}

#[test]
fn depth_one_paths_print_exactly_the_direct_lines() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &["src/b.ts", "--depth", "1", "--format", "paths"],
    );

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        stdout(&out),
        "import src/c.ts\nimporter src/a.ts\nimporter src/d.ts\n"
    );
}

#[test]
fn depth_two_paths_add_the_next_level() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &["src/b.ts", "--depth", "2", "--format", "paths"],
    );

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        stdout(&out),
        "import src/c.ts\nimport src/f.ts\nimporter src/a.ts\nimporter src/d.ts\nimporter src/e.ts\n"
    );
}

#[test]
fn paths_without_depth_print_the_closure() {
    let repo = chain_repo();
    let out = inspect(repo.path(), &["src/b.ts", "--format", "paths"]);

    assert!(out.status.success());
    assert_eq!(stdout(&out).lines().count(), 5);
}

#[test]
fn json_with_depth_one_has_only_files_within_depth_one() {
    let repo = chain_repo();
    let out = inspect(repo.path(), &["src/b.ts", "--depth", "1"]);

    assert!(out.status.success());
    assert_eq!(
        json_node_paths(&out),
        vec!["src/a.ts", "src/b.ts", "src/c.ts", "src/d.ts"]
    );
}

#[test]
fn json_without_depth_keeps_the_full_closure() {
    let repo = chain_repo();
    let out = inspect(repo.path(), &["src/b.ts"]);

    assert!(out.status.success());
    assert_eq!(json_node_paths(&out).len(), 6);
}

#[test]
fn svg_with_depth_one_omits_files_beyond_depth_one() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &["src/b.ts", "--depth", "1", "--format", "svg"],
    );

    assert!(out.status.success());
    let svg = stdout(&out);
    assert!(svg.contains("src/c.ts"));
    assert!(!svg.contains("src/f.ts"));
    assert!(!svg.contains("src/e.ts"));
}

#[test]
fn missing_file_with_paths_prints_nothing_on_stdout_and_one_stderr_line() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &["src/missing.ts", "--depth", "1", "--format", "paths"],
    );

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr.lines().count(), 1, "stderr: {stderr}");
    assert!(stderr.contains("src/missing.ts"));
}

#[test]
fn paths_apply_the_exclude_filter() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &[
            "src/b.ts",
            "--depth",
            "1",
            "--format",
            "paths",
            "--exclude",
            "kind=Resolved",
        ],
    );

    assert!(out.status.success());
    assert_eq!(stdout(&out), "");
}

fn stderr_lines(output: &Output) -> Vec<String> {
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn max_one_cuts_the_importer_list_and_prints_the_stderr_line() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &[
            "src/b.ts", "--depth", "1", "--format", "paths", "--max", "1",
        ],
    );

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(stdout(&out), "import src/c.ts\nimporter src/a.ts\n");
    let expected = "soll: 0 more import(s) and 1 more importer(s) not printed (--max 1)";
    let matching = stderr_lines(&out)
        .iter()
        .filter(|l| l.starts_with("soll: "))
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(matching, vec![expected.to_string()]);
}

#[test]
fn max_one_cuts_both_directions_of_the_closure() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &["src/b.ts", "--format", "paths", "--max", "1"],
    );

    assert!(out.status.success());
    assert_eq!(stdout(&out), "import src/c.ts\nimporter src/a.ts\n");
    assert!(stderr_lines(&out).contains(
        &"soll: 1 more import(s) and 2 more importer(s) not printed (--max 1)".to_string()
    ));
}

#[test]
fn max_zero_prints_no_lines_and_counts_every_cut_line() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &[
            "src/b.ts", "--depth", "1", "--format", "paths", "--max", "0",
        ],
    );

    assert!(out.status.success());
    assert_eq!(stdout(&out), "");
    assert!(stderr_lines(&out).contains(
        &"soll: 1 more import(s) and 2 more importer(s) not printed (--max 0)".to_string()
    ));
}

#[test]
fn max_at_or_above_the_list_sizes_prints_all_lines_and_no_stderr_line() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &[
            "src/b.ts", "--depth", "1", "--format", "paths", "--max", "2",
        ],
    );

    assert!(out.status.success());
    assert_eq!(
        stdout(&out),
        "import src/c.ts\nimporter src/a.ts\nimporter src/d.ts\n"
    );
    assert!(
        !stderr_lines(&out).iter().any(|l| l.starts_with("soll: ")),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn max_with_json_format_is_an_error_with_one_stderr_line() {
    let repo = chain_repo();
    let out = inspect(repo.path(), &["src/b.ts", "--format", "json", "--max", "1"]);

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "");
    let lines = stderr_lines(&out);
    assert_eq!(lines.len(), 1, "stderr: {lines:?}");
    assert!(lines[0].contains("--max"), "stderr: {lines:?}");
}

#[test]
fn max_without_format_is_an_error_with_one_stderr_line() {
    let repo = chain_repo();
    let out = inspect(repo.path(), &["src/b.ts", "--max", "1"]);

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "");
    assert_eq!(stderr_lines(&out).len(), 1);
}

#[test]
fn max_with_svg_format_is_an_error_with_one_stderr_line() {
    let repo = chain_repo();
    let out = inspect(repo.path(), &["src/b.ts", "--format", "svg", "--max", "1"]);

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "");
    assert_eq!(stderr_lines(&out).len(), 1);
}

fn cycle_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    let files = [
        (
            "src/a.ts",
            "import { b } from './b';\nexport const a = b;\n",
        ),
        (
            "src/b.ts",
            "import { c } from './c';\nexport const b = c;\n",
        ),
        (
            "src/c.ts",
            "import { a } from './a';\nexport const c = a;\n",
        ),
        (
            "src/d.ts",
            "import { c } from './c';\nexport const d = c;\n",
        ),
    ];
    for (path, content) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

#[test]
fn depth_two_paths_list_the_importers_of_a_file_in_a_cycle() {
    let repo = cycle_repo();
    let out = inspect(
        repo.path(),
        &["src/a.ts", "--depth", "2", "--format", "paths"],
    );

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        stdout(&out),
        "import src/b.ts\nimport src/c.ts\nimporter src/b.ts\nimporter src/c.ts\nimporter src/d.ts\n"
    );
}

fn assert_rejected_with_paths(repo: &TempDir, extra: &[&str], flag: &str) {
    let mut args = vec!["src/b.ts", "--format", "paths"];
    args.extend_from_slice(extra);
    let out = inspect(repo.path(), &args);

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "");
    let lines = stderr_lines(&out);
    assert_eq!(lines.len(), 1, "stderr: {lines:?}");
    assert!(lines[0].contains(flag), "stderr: {lines:?}");
}

#[test]
fn output_with_paths_format_is_an_error_with_one_stderr_line() {
    let repo = chain_repo();
    assert_rejected_with_paths(&repo, &["--output", "graph.svg"], "--output");
    assert!(!repo.path().join("graph.svg").exists());
}

#[test]
fn hide_with_paths_format_is_an_error_with_one_stderr_line() {
    let repo = chain_repo();
    assert_rejected_with_paths(&repo, &["--hide", "annotations"], "--hide");
}

#[test]
fn show_with_paths_format_is_an_error_with_one_stderr_line() {
    let repo = chain_repo();
    assert_rejected_with_paths(&repo, &["--show", "testCase"], "--show");
}

const DIAGNOSTICS_NOTE: &str = "note: 1 diagnostics; run without --format paths to read them";

fn unresolved_import_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    let files = [
        (
            "src/main.ts",
            "import { dep } from './dep';\nimport { gone } from './missing';\nexport const main = dep + gone;\n",
        ),
        ("src/dep.ts", "export const dep = 1;\n"),
    ];
    for (path, content) in files {
        let full = root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

#[test]
fn paths_with_an_unresolved_import_print_the_paths_and_one_diagnostics_note() {
    let repo = unresolved_import_repo();
    let out = inspect(repo.path(), &["src/main.ts", "--format", "paths"]);

    assert_eq!(out.status.code(), Some(0), "{:?}", stderr_lines(&out));
    assert_eq!(stdout(&out), "import src/dep.ts\n");
    assert_eq!(stderr_lines(&out), vec![DIAGNOSTICS_NOTE.to_string()]);
}

#[test]
fn strict_paths_with_an_unresolved_import_exit_one_after_the_paths_and_the_note() {
    let repo = unresolved_import_repo();
    let out = inspect(
        repo.path(),
        &["src/main.ts", "--format", "paths", "--strict"],
    );

    assert_eq!(out.status.code(), Some(1), "{:?}", stderr_lines(&out));
    assert_eq!(stdout(&out), "import src/dep.ts\n");
    assert_eq!(stderr_lines(&out), vec![DIAGNOSTICS_NOTE.to_string()]);
}

#[test]
fn strict_paths_without_diagnostics_exit_zero_and_print_no_note() {
    let repo = chain_repo();
    let out = inspect(
        repo.path(),
        &["src/b.ts", "--depth", "1", "--format", "paths", "--strict"],
    );

    assert_eq!(out.status.code(), Some(0), "{:?}", stderr_lines(&out));
    assert_eq!(
        stdout(&out),
        "import src/c.ts\nimporter src/a.ts\nimporter src/d.ts\n"
    );
    assert_eq!(stderr_lines(&out), Vec::<String>::new());
}
