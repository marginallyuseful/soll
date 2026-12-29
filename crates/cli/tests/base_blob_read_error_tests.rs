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

fn origin_with_renamed_path_dependency() -> Origin {
    origin_with_marked_path_dependency(b"")
}

fn origin_with_marked_path_dependency(marker: &[u8]) -> Origin {
    let (dir, origin) = init_origin();
    std::fs::remove_file(origin.join("index.ts")).unwrap();
    std::fs::write(
        origin.join("Cargo.toml"),
        "[workspace]\nmembers = [\"x\", \"y\", \"z\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    for member in ["x/src", "x/tests", "y/src", "z/src"] {
        std::fs::create_dir_all(origin.join(member)).unwrap();
    }
    std::fs::write(origin.join("x/src/lib.rs"), "pub fn x() {}\n").unwrap();
    std::fs::write(origin.join("x/tests/t.rs"), "#[test]\nfn t() {}\n").unwrap();
    std::fs::write(origin.join("y/src/lib.rs"), "pub fn y() {}\n").unwrap();
    std::fs::write(origin.join("z/src/lib.rs"), "pub fn z() {}\n").unwrap();
    let package = |name: &str, dependencies: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{dependencies}"
        )
    };
    std::fs::write(
        origin.join("x/Cargo.toml"),
        package("x", "y = { path = \"../y\" }\n"),
    )
    .unwrap();
    let mut base_y = if marker.is_empty() {
        Vec::new()
    } else {
        [b"# ".as_slice(), marker, b"\n"].concat()
    };
    base_y.extend_from_slice(package("y", "").as_bytes());
    std::fs::write(origin.join("y/Cargo.toml"), base_y).unwrap();
    std::fs::write(origin.join("z/Cargo.toml"), package("z", "")).unwrap();
    let base = commit_all(&origin, "base");
    std::fs::write(origin.join("y/Cargo.toml"), package("yy", "")).unwrap();
    commit_all(&origin, "rename y");
    Origin { dir, base }
}

fn renamed_dependency_run(root: &Path) -> Run {
    run_soll(
        root,
        &[
            "affected",
            "--changed",
            "y/Cargo.toml",
            "--base",
            "HEAD~1",
            "--task",
            "test",
            "--strict",
            "--no-cache",
        ],
    )
}

#[test]
fn unreadable_base_of_a_cargo_manifest_keeps_the_selection_of_a_full_clone() {
    let origin = origin_with_renamed_path_dependency();
    let full = clone_of(&origin, "full", &[]);
    let blobless = clone_of(&origin, "blobless", &["--filter=blob:none"]);
    cut_remote(&blobless);

    let reference = renamed_dependency_run(&full);
    let run = renamed_dependency_run(&blobless);

    let wanted = affected_paths(&reference);
    let found = affected_paths(&run);
    assert!(
        wanted.contains(&"x/tests/t.rs".to_string()),
        "envelope: {}",
        reference.envelope
    );
    let lost: Vec<&String> = wanted.iter().filter(|path| !found.contains(path)).collect();
    assert!(
        lost.is_empty(),
        "lost: {lost:?}\nenvelope: {}",
        run.envelope
    );
    assert_eq!(base_errors(&run).len(), 1, "envelope: {}", run.envelope);
    assert_eq!(run.code, 1);
}

fn node_lock(importer: &str, package: &str, version: &str, marker: &[u8]) -> Vec<u8> {
    let mut text = Vec::new();
    if !marker.is_empty() {
        text.extend_from_slice(&[b"# ".as_slice(), marker, b"\n"].concat());
    }
    text.extend_from_slice(
        format!(
            "lockfileVersion: '9.0'\nimporters:\n  packages/{importer}:\n    dependencies:\n      {package}:\n        specifier: {version}\n        version: {version}\npackages:\n  {package}@{version}:\n    resolution: {{integrity: sha512-{package}{version}==}}\nsnapshots:\n  {package}@{version}: {{}}\n"
        )
        .as_bytes(),
    );
    text
}

fn node_manifest(name: &str, dependencies: &str, marker: &[u8]) -> Vec<u8> {
    [
        format!("{{\"name\":\"{name}\",\"main\":\"src/index.ts\",\"description\":\"").as_bytes(),
        marker,
        format!("\",\"dependencies\":{{{dependencies}}}}}\n").as_bytes(),
    ]
    .concat()
}

fn origin_with_renamed_node_dependency(marker: &[u8]) -> Origin {
    let (dir, origin) = init_origin();
    std::fs::remove_file(origin.join("index.ts")).unwrap();
    std::fs::write(
        origin.join("package.json"),
        "{\"name\":\"root\",\"private\":true}\n",
    )
    .unwrap();
    std::fs::write(
        origin.join("pnpm-workspace.yaml"),
        "packages:\n  - 'packages/*'\n",
    )
    .unwrap();
    for member in ["a", "b"] {
        std::fs::create_dir_all(origin.join("packages").join(member).join("src")).unwrap();
    }
    std::fs::write(
        origin.join("packages/a/src/index.ts"),
        "import pad from 'left-pad';\nexport const a = pad;\n",
    )
    .unwrap();
    std::fs::write(
        origin.join("packages/a/src/index.test.ts"),
        "import { a } from './index';\ntest('a', () => a);\n",
    )
    .unwrap();
    std::fs::write(
        origin.join("packages/b/src/index.ts"),
        "import { a } from '../../a/src/index';\nexport const b = a;\n",
    )
    .unwrap();
    std::fs::write(
        origin.join("packages/b/src/index.test.ts"),
        "import { b } from './index';\ntest('b', () => b);\n",
    )
    .unwrap();
    std::fs::write(
        origin.join("packages/b/package.json"),
        node_manifest("b", "\"pad-left\":\"2.0.0\"", b"x"),
    )
    .unwrap();
    std::fs::write(
        origin.join("packages/a/package.json"),
        node_manifest("a", "\"left-pad\":\"1.3.0\"", marker),
    )
    .unwrap();
    std::fs::write(
        origin.join(LOCKFILE),
        node_lock("a", "left-pad", "1.3.0", marker),
    )
    .unwrap();
    let base = commit_all(&origin, "base");
    std::fs::write(
        origin.join("packages/a/package.json"),
        node_manifest("a", "\"pad-left\":\"2.0.0\"", b"x"),
    )
    .unwrap();
    std::fs::write(
        origin.join(LOCKFILE),
        node_lock("a", "pad-left", "2.0.0", b""),
    )
    .unwrap();
    commit_all(&origin, "rename the dependency package");
    Origin { dir, base }
}

fn changed_run(root: &Path, changed: &str) -> Run {
    run_soll(
        root,
        &[
            "affected",
            "--changed",
            changed,
            "--base",
            "HEAD~1",
            "--task",
            "test",
            "--strict",
            "--no-cache",
        ],
    )
}

fn lost_files(wanted: &Run, found: &Run) -> Vec<String> {
    let found = affected_paths(found);
    affected_paths(wanted)
        .into_iter()
        .filter(|path| !found.contains(path))
        .collect()
}

#[test]
fn unreadable_base_of_a_node_manifest_keeps_the_selection_of_a_full_clone() {
    let origin = origin_with_renamed_node_dependency(b"");
    let full = clone_of(&origin, "full", &[]);
    let blobless = clone_of(&origin, "blobless", &["--filter=blob:none"]);
    cut_remote(&blobless);

    for changed in ["packages/a/package.json", LOCKFILE] {
        let reference = changed_run(&full, changed);
        let run = changed_run(&blobless, changed);

        let lost = lost_files(&reference, &run);
        assert!(
            lost.is_empty(),
            "{changed} lost: {lost:?}\nenvelope: {}",
            run.envelope
        );
        assert!(
            affected_paths(&reference).contains(&"packages/a/src/index.test.ts".to_string()),
            "{changed} envelope: {}",
            reference.envelope
        );
    }
    let lockfile_run = changed_run(&blobless, LOCKFILE);
    let errors = base_errors(&lockfile_run);
    assert_eq!(errors.len(), 1, "envelope: {}", lockfile_run.envelope);
    assert_eq!(errors[0]["file"], LOCKFILE);
    assert_eq!(lockfile_run.code, 1);
}

#[test]
fn removed_dependency_package_needs_the_base_text_of_the_lockfile() {
    let origin = origin_with_renamed_node_dependency(b"");
    let full = clone_of(&origin, "full", &[]);

    let run = changed_run(&full, LOCKFILE);

    assert_eq!(run.envelope["data"]["deopts"], serde_json::json!([]));
    assert!(
        run.envelope["data"]["changedPackages"]
            .as_array()
            .expect("changed packages")
            .contains(&serde_json::json!("left-pad")),
        "envelope: {}",
        run.envelope
    );
    assert!(
        affected_paths(&run).contains(&"packages/a/src/index.test.ts".to_string()),
        "envelope: {}",
        run.envelope
    );
}

fn non_utf8_selection_run(path: &str, marker: &[u8]) -> Run {
    if path == "y/Cargo.toml" {
        let origin = origin_with_marked_path_dependency(marker);
        let full = clone_of(&origin, "full", &[]);
        return renamed_dependency_run(&full);
    }
    let origin = origin_with_renamed_node_dependency(marker);
    let full = clone_of(&origin, "full", &[]);
    changed_run(&full, path)
}

#[test]
fn base_manifest_that_is_not_utf8_keeps_the_selection_of_a_readable_base() {
    for path in ["packages/a/package.json", LOCKFILE, "y/Cargo.toml"] {
        let readable = non_utf8_selection_run(path, b"ok");
        let binary = non_utf8_selection_run(path, &[0xff, 0xfe]);

        let lost = lost_files(&readable, &binary);
        assert!(
            lost.is_empty(),
            "{path} lost: {lost:?}\nenvelope: {}",
            binary.envelope
        );
    }
}

fn unborn_repository_with_lockfile() -> (TempDir, PathBuf) {
    let (dir, repo) = init_origin();
    std::fs::write(repo.join("package.json"), "{\"name\":\"app\"}\n").unwrap();
    std::fs::write(repo.join(LOCKFILE), pnpm_lock("4.17.21")).unwrap();
    (dir, repo)
}

fn strict_test_run(root: &Path) -> Run {
    run_soll(
        root,
        &[
            "affected",
            "--strict",
            "--task",
            "test",
            "--format",
            "json",
            "--no-cache",
        ],
    )
}

#[test]
fn repository_with_no_commit_gives_no_base_error() {
    let (dir, repo) = unborn_repository_with_lockfile();
    git(&repo, &["add", "-A"]);

    let run = strict_test_run(&repo);

    assert!(base_errors(&run).is_empty(), "envelope: {}", run.envelope);
    assert!(
        run.envelope["errors"]
            .as_array()
            .is_none_or(|errors| errors.is_empty()),
        "envelope: {}",
        run.envelope
    );
    assert_eq!(run.code, 0, "envelope: {}", run.envelope);
    drop(dir);
}

#[test]
fn orphan_checkout_gives_no_base_error() {
    let (dir, repo) = init_origin();
    commit_all(&repo, "first");
    git(&repo, &["checkout", "-q", "--orphan", "fresh"]);
    std::fs::write(repo.join("package.json"), "{\"name\":\"app\"}\n").unwrap();
    std::fs::write(repo.join(LOCKFILE), pnpm_lock("4.17.21")).unwrap();
    git(&repo, &["add", "-A"]);

    let run = strict_test_run(&repo);

    assert!(base_errors(&run).is_empty(), "envelope: {}", run.envelope);
    assert_eq!(run.code, 0, "envelope: {}", run.envelope);
    drop(dir);
}

#[test]
fn explicit_base_in_a_repository_with_no_commit_still_gives_a_message() {
    let (dir, repo) = unborn_repository_with_lockfile();
    git(&repo, &["add", "-A"]);

    let run = run_soll(
        &repo,
        &[
            "affected",
            "--changed",
            LOCKFILE,
            "--base",
            "HEAD",
            "--strict",
        ],
    );

    assert_eq!(base_errors(&run).len(), 1, "envelope: {}", run.envelope);
    assert_eq!(run.code, 1);
    drop(dir);
}
