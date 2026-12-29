use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

const LOCKFILE: &str = "pnpm-lock.yaml";
const NO_BASE_REASON: &str = "no base pre-image available";
const WORKFLOW: &str = ".github/workflows/ci.yml";
const ERROR_CODE: &str = "BASE_BLOB_UNREADABLE";

fn pnpm_lock(lodash_version: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\npackages:\n  lodash@{lodash_version}:\n    resolution: {{integrity: sha512-v{lodash_version}==}}\n"
    )
}

fn git_output(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

fn git(root: &Path, args: &[&str]) {
    git_output(root, args);
}

fn commit_all(root: &Path, message: &str) -> String {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", message]);
    git_output(root, &["rev-parse", "HEAD"])
}

struct Origin {
    dir: TempDir,
    base: String,
}

impl Origin {
    fn path(&self) -> PathBuf {
        self.dir.path().join("origin")
    }
}

fn init_origin() -> (TempDir, PathBuf) {
    let dir = TempDir::new().expect("create temp dir");
    let origin = dir.path().join("origin");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "--initial-branch=main"]);
    git(&origin, &["config", "commit.gpgsign", "false"]);
    git(&origin, &["config", "uploadpack.allowFilter", "true"]);
    git(
        &origin,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    std::fs::write(origin.join("index.ts"), "export const x = 1;\n").unwrap();
    (dir, origin)
}

fn origin_with_changed_lockfile() -> Origin {
    let (dir, origin) = init_origin();
    std::fs::write(origin.join(LOCKFILE), pnpm_lock("4.17.20")).unwrap();
    let base = commit_all(&origin, "base");
    std::fs::write(origin.join(LOCKFILE), pnpm_lock("4.17.21")).unwrap();
    commit_all(&origin, "bump");
    Origin { dir, base }
}

fn workflow(step: &str) -> String {
    format!(
        "name: ci\non: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: {step}\n"
    )
}

fn origin_with_changed_workflow() -> Origin {
    let (dir, origin) = init_origin();
    std::fs::create_dir_all(origin.join(".github/workflows")).unwrap();
    std::fs::write(origin.join(WORKFLOW), workflow("echo one")).unwrap();
    let base = commit_all(&origin, "base");
    std::fs::write(origin.join(WORKFLOW), workflow("echo two")).unwrap();
    commit_all(&origin, "edit workflow");
    Origin { dir, base }
}

fn origin_with_new_lockfile() -> Origin {
    let (dir, origin) = init_origin();
    let base = commit_all(&origin, "base");
    std::fs::write(origin.join(LOCKFILE), pnpm_lock("4.17.21")).unwrap();
    commit_all(&origin, "add lockfile");
    Origin { dir, base }
}

fn clone_of(origin: &Origin, name: &str, extra: &[&str]) -> PathBuf {
    let target = origin.dir.path().join(name);
    let url = format!("file://{}", origin.path().display());
    let mut args = vec!["clone", "-q"];
    args.extend_from_slice(extra);
    args.push(&url);
    args.push(name);
    git(origin.dir.path(), &args);
    git(&target, &["config", "commit.gpgsign", "false"]);
    target
}

fn cut_remote(clone: &Path) {
    git(clone, &["remote", "set-url", "origin", "../removed-remote"]);
}

struct Run {
    envelope: serde_json::Value,
    code: i32,
}

fn run_soll(root: &Path, args: &[&str]) -> Run {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let envelope = serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    Run {
        envelope,
        code: output.status.code().expect("exit code"),
    }
}

fn base_errors(run: &Run) -> Vec<serde_json::Value> {
    run.envelope["errors"]
        .as_array()
        .expect("errors must be an array")
        .iter()
        .filter(|error| error["code"] == ERROR_CODE)
        .cloned()
        .collect()
}

fn deopt_reasons(run: &Run) -> Vec<String> {
    run.envelope["data"]["deopts"]
        .as_array()
        .expect("deopts must be an array")
        .iter()
        .map(|deopt| deopt["reason"].as_str().expect("reason").to_string())
        .collect()
}

fn affected_paths(run: &Run) -> Vec<String> {
    run.envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|file| file["path"].as_str().expect("path").to_string())
        .collect()
}

#[test]
fn blobless_clone_with_unreachable_remote_names_the_unreadable_base_blob() {
    let origin = origin_with_changed_lockfile();
    let clone = clone_of(&origin, "clone", &["--filter=blob:none"]);
    cut_remote(&clone);

    let run = run_soll(&clone, &["affected", "--base", &origin.base]);

    let errors = base_errors(&run);
    assert_eq!(errors.len(), 1, "envelope: {}", run.envelope);
    assert_eq!(errors[0]["file"], LOCKFILE);
    let message = errors[0]["message"].as_str().expect("message");
    assert!(message.contains(LOCKFILE), "message: {message}");
    assert!(message.contains(&origin.base), "message: {message}");
    assert!(message.contains("fatal:"), "message: {message}");
    assert_eq!(run.code, 0);
}

#[test]
fn unreadable_base_blob_keeps_the_workspace_deopt_and_its_selection() {
    let origin = origin_with_changed_lockfile();
    let clone = clone_of(&origin, "clone", &["--filter=blob:none"]);
    cut_remote(&clone);

    let run = run_soll(&clone, &["affected", "--base", &origin.base]);

    assert_eq!(deopt_reasons(&run), vec![NO_BASE_REASON.to_string()]);
    let paths = affected_paths(&run);
    assert!(paths.contains(&"index.ts".to_string()), "paths: {paths:?}");
    assert!(paths.contains(&LOCKFILE.to_string()), "paths: {paths:?}");
}

#[test]
fn strict_run_with_unreadable_base_blob_exits_one() {
    let origin = origin_with_changed_lockfile();
    let clone = clone_of(&origin, "clone", &["--filter=blob:none"]);
    cut_remote(&clone);

    let run = run_soll(&clone, &["affected", "--base", &origin.base, "--strict"]);

    assert_eq!(base_errors(&run).len(), 1, "envelope: {}", run.envelope);
    assert_eq!(run.code, 1);
}

#[test]
fn unreadable_base_blob_is_named_with_an_explicit_changed_list() {
    let origin = origin_with_changed_lockfile();
    let clone = clone_of(&origin, "clone", &["--filter=blob:none"]);
    cut_remote(&clone);

    let run = run_soll(
        &clone,
        &["affected", "--changed", LOCKFILE, "--base", &origin.base],
    );

    assert_eq!(base_errors(&run).len(), 1, "envelope: {}", run.envelope);
    assert_eq!(deopt_reasons(&run), vec![NO_BASE_REASON.to_string()]);
}

#[test]
fn unreadable_base_blob_of_a_workflow_is_named_and_selects_all_jobs() {
    let origin = origin_with_changed_workflow();
    let clone = clone_of(&origin, "clone", &["--filter=blob:none"]);
    cut_remote(&clone);

    let run = run_soll(&clone, &["affected", "--base", &origin.base, "--strict"]);

    let errors = base_errors(&run);
    assert_eq!(errors.len(), 1, "envelope: {}", run.envelope);
    assert_eq!(errors[0]["file"], WORKFLOW);
    let jobs = &run.envelope["data"]["files"][0]["annotations"]["gha.affected_jobs"];
    assert_eq!(
        jobs,
        &serde_json::json!(["build"]),
        "envelope: {}",
        run.envelope
    );
    assert_eq!(run.code, 1);
}

#[test]
fn full_clone_reads_the_base_blob_without_a_message() {
    let origin = origin_with_changed_lockfile();
    let clone = clone_of(&origin, "clone", &[]);
    cut_remote(&clone);

    let run = run_soll(&clone, &["affected", "--base", &origin.base, "--strict"]);

    assert!(base_errors(&run).is_empty(), "envelope: {}", run.envelope);
    assert!(deopt_reasons(&run).is_empty(), "envelope: {}", run.envelope);
    assert_eq!(run.code, 0);
}

#[test]
fn new_file_in_a_blobless_clone_gives_no_message() {
    let origin = origin_with_new_lockfile();
    let clone = clone_of(&origin, "clone", &["--filter=blob:none"]);
    cut_remote(&clone);

    let run = run_soll(&clone, &["affected", "--base", &origin.base, "--strict"]);

    assert!(base_errors(&run).is_empty(), "envelope: {}", run.envelope);
    assert_eq!(deopt_reasons(&run), vec![NO_BASE_REASON.to_string()]);
    assert_eq!(run.code, 0);
}

#[test]
fn directory_in_the_base_is_a_new_file_without_a_message() {
    let (dir, origin) = init_origin();
    std::fs::create_dir_all(origin.join(LOCKFILE)).unwrap();
    std::fs::write(origin.join(LOCKFILE).join("note.txt"), "note\n").unwrap();
    let base = commit_all(&origin, "base");
    std::fs::remove_dir_all(origin.join(LOCKFILE)).unwrap();
    std::fs::write(origin.join(LOCKFILE), pnpm_lock("4.17.21")).unwrap();
    commit_all(&origin, "replace directory");

    let run = run_soll(&origin, &["affected", "--base", &base, "--strict"]);

    assert!(base_errors(&run).is_empty(), "envelope: {}", run.envelope);
    assert_eq!(deopt_reasons(&run).len(), 1, "envelope: {}", run.envelope);
    assert_eq!(run.code, 0);
    drop(dir);
}

#[test]
fn submodule_entry_in_the_base_is_a_new_file_without_a_message() {
    let (dir, origin) = init_origin();
    let sub_commit = "1111111111111111111111111111111111111111";
    git(
        &origin,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sub_commit},{LOCKFILE}"),
        ],
    );
    git(&origin, &["add", "index.ts"]);
    git(&origin, &["commit", "-m", "base"]);
    let base = git_output(&origin, &["rev-parse", "HEAD"]);
    git(&origin, &["rm", "-q", "--cached", LOCKFILE]);
    std::fs::write(origin.join(LOCKFILE), pnpm_lock("4.17.21")).unwrap();
    commit_all(&origin, "replace submodule");

    let run = run_soll(&origin, &["affected", "--base", &base, "--strict"]);

    assert!(base_errors(&run).is_empty(), "envelope: {}", run.envelope);
    assert_eq!(deopt_reasons(&run).len(), 1, "envelope: {}", run.envelope);
    assert_eq!(run.code, 0);
    drop(dir);
}

#[test]
fn root_commit_has_an_empty_base_and_no_error() {
    let (dir, origin) = init_origin();
    std::fs::write(origin.join(LOCKFILE), pnpm_lock("4.17.21")).unwrap();
    commit_all(&origin, "root");

    let run = run_soll(&origin, &["affected", "--changed", LOCKFILE, "--strict"]);

    assert!(base_errors(&run).is_empty(), "envelope: {}", run.envelope);
    assert_eq!(deopt_reasons(&run), vec![NO_BASE_REASON.to_string()]);
    assert_eq!(run.code, 0, "envelope: {}", run.envelope);
    drop(dir);
}

#[test]
fn root_commit_with_a_second_commit_still_reads_the_parent() {
    let (dir, origin) = init_origin();
    std::fs::write(origin.join(LOCKFILE), pnpm_lock("4.17.20")).unwrap();
    commit_all(&origin, "root");
    std::fs::write(origin.join(LOCKFILE), pnpm_lock("4.17.21")).unwrap();
    commit_all(&origin, "second");

    let run = run_soll(&origin, &["affected", "--changed", LOCKFILE, "--strict"]);

    assert!(base_errors(&run).is_empty(), "envelope: {}", run.envelope);
    assert_eq!(run.code, 0, "envelope: {}", run.envelope);
    drop(dir);
}

#[test]
fn explicit_base_that_does_not_exist_in_a_root_commit_repository_gives_a_message() {
    let (dir, origin) = init_origin();
    std::fs::write(origin.join(LOCKFILE), pnpm_lock("4.17.21")).unwrap();
    commit_all(&origin, "root");

    let run = run_soll(
        &origin,
        &[
            "affected",
            "--changed",
            LOCKFILE,
            "--base",
            "HEAD~1",
            "--strict",
        ],
    );

    assert_eq!(base_errors(&run).len(), 1, "envelope: {}", run.envelope);
    assert_eq!(run.code, 1);
    drop(dir);
}

#[test]
fn shallow_clone_without_the_base_commit_gives_a_message() {
    let origin = origin_with_changed_lockfile();
    let clone = clone_of(&origin, "clone", &["--depth", "1"]);

    let run = run_soll(&clone, &["affected", "--changed", LOCKFILE, "--strict"]);

    let errors = base_errors(&run);
    assert_eq!(errors.len(), 1, "envelope: {}", run.envelope);
    assert_eq!(errors[0]["file"], LOCKFILE);
    let message = errors[0]["message"].as_str().expect("message");
    assert!(message.contains("HEAD~1"), "message: {message}");
    assert_eq!(deopt_reasons(&run), vec![NO_BASE_REASON.to_string()]);
    assert_eq!(run.code, 1);
}

#[test]
fn shallow_clone_with_an_explicit_base_outside_its_history_gives_a_message() {
    let origin = origin_with_changed_lockfile();
    let clone = clone_of(&origin, "clone", &["--depth", "1"]);

    let run = run_soll(
        &clone,
        &["affected", "--changed", LOCKFILE, "--base", &origin.base],
    );

    let errors = base_errors(&run);
    assert_eq!(errors.len(), 1, "envelope: {}", run.envelope);
    let message = errors[0]["message"].as_str().expect("message");
    assert!(message.contains(&origin.base), "message: {message}");
    assert_eq!(deopt_reasons(&run), vec![NO_BASE_REASON.to_string()]);
}

fn origin_with_changed_cargo_manifest() -> Origin {
    let (dir, origin) = init_origin();
    std::fs::create_dir_all(origin.join("member/src")).unwrap();
    std::fs::write(
        origin.join("Cargo.toml"),
        "[workspace]\nmembers = [\"member\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    std::fs::write(origin.join("member/src/lib.rs"), "#[test]\nfn t() {}\n").unwrap();
    let manifest = |version: &str| {
        format!("[package]\nname = \"member\"\nversion = \"{version}\"\nedition = \"2021\"\n")
    };
    std::fs::write(origin.join("member/Cargo.toml"), manifest("0.1.0")).unwrap();
    let base = commit_all(&origin, "base");
    std::fs::write(origin.join("member/Cargo.toml"), manifest("0.2.0")).unwrap();
    commit_all(&origin, "bump");
    Origin { dir, base }
}

#[test]
fn shallow_clone_with_a_changed_cargo_manifest_gives_a_message() {
    let origin = origin_with_changed_cargo_manifest();
    let clone = clone_of(&origin, "clone", &["--depth", "1"]);

    let run = run_soll(
        &clone,
        &[
            "affected",
            "--changed",
            "member/Cargo.toml",
            "--base",
            &origin.base,
            "--strict",
        ],
    );

    let errors = base_errors(&run);
    assert_eq!(errors.len(), 1, "envelope: {}", run.envelope);
    assert_eq!(errors[0]["file"], "member/Cargo.toml");
    assert_eq!(run.code, 1);
}
