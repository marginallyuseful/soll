use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "commit.gpgsign")
        .env("GIT_CONFIG_VALUE_0", "false")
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

fn scratch() -> TempDir {
    TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory")
}

const READER: &str = "import { readFileSync } from \"node:fs\";\nimport { join } from \"node:path\";\nreadFileSync(join(process.cwd(), \"vendor\", \"data.json\"), \"utf8\");\n";
const LISTER: &str = "import { readdirSync } from \"node:fs\";\nimport { join } from \"node:path\";\nreaddirSync(join(process.cwd(), \"vendor\", \"listed\"));\n";

fn donor_repository(root: &Path) {
    write_file(root, "README.md", "readme\n");
    write_file(root, "data.json", "{ \"kit\": true }\n");
    write_file(root, "lib/x.ts", "export const x = 1;\n");
    write_file(root, "lib/unused.ts", "export const unused = 1;\n");
    write_file(root, "listed/one.json", "{ \"one\": 1 }\n");
    write_file(root, "listed/two.json", "{ \"two\": 2 }\n");
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "donor"]);
}

fn fixture() -> (TempDir, TempDir) {
    let donor = scratch();
    donor_repository(donor.path());
    let parent = scratch();
    let root = parent.path();
    write_file(root, "src/a.ts", "export const a = 1;\n");
    write_file(
        root,
        "test/a.test.ts",
        "import { a } from \"../src/a.js\";\nconsole.log(a);\n",
    );
    write_file(
        root,
        "test/vendored.test.ts",
        "import { x } from \"../vendor/lib/x.js\";\nconsole.log(x);\n",
    );
    write_file(root, "test/reads.test.ts", READER);
    write_file(root, "test/lists.test.ts", LISTER);
    write_file(root, "test/plain.test.ts", "console.log(1);\n");
    git(root, &["init", "--quiet"]);
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "fixture"]);
    let url = donor.path().to_str().expect("a path").to_string();
    git(root, &["submodule", "--quiet", "add", &url, "vendor"]);
    git(root, &["commit", "--quiet", "-m", "submodule"]);
    write_file(root, "src/a.ts", "export const a = 2;\n");
    git(root, &["commit", "--quiet", "-am", "edit"]);
    (parent, donor)
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    envelope: Value,
}

impl Run {
    fn selected(&self) -> Vec<String> {
        let mut paths: Vec<String> = self.envelope["data"]["files"]
            .as_array()
            .map(|files| {
                files
                    .iter()
                    .filter_map(|file| file.as_str().or_else(|| file["path"].as_str()))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        paths.sort();
        paths
    }

    fn tests(&self) -> Vec<String> {
        let mut tests = self.selected();
        tests.retain(|path| path.ends_with(".test.ts"));
        tests
    }
}

fn run_affected(root: &Path, task: Option<&str>, args: &[&str]) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_soll"));
    command.arg("affected");
    if let Some(task) = task {
        command.args(["--task", task]);
    }
    command.arg("--no-cache").args(args).current_dir(root);
    for variable in soll_discovery::ci::CI_VARIABLES {
        command.env_remove(variable);
    }
    let output = command.output().expect("soll runs");
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let envelope = serde_json::from_str(&stdout).unwrap_or(Value::Null);
    Run {
        code: output.status.code(),
        stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        envelope,
    }
}

const TASKS: &[Option<&str>] = &[Some("test"), None];

const BASES: &[(&str, &[&str])] = &[
    ("without a base", &[]),
    ("--base HEAD", &["--base", "HEAD"]),
    ("--base HEAD~1", &["--base", "HEAD~1"]),
    (
        "--base HEAD --include-untracked",
        &["--base", "HEAD", "--include-untracked"],
    ),
];

fn for_each_run(root: &Path, check: impl Fn(&str, &Run)) {
    for task in TASKS {
        for (label, args) in BASES {
            let run = run_affected(root, *task, args);
            let name = format!("{} {label}", task.unwrap_or("default task"));
            assert!(
                !run.stdout.contains("CHANGED_FILE_NOT_IN_GRAPH") && run.code == Some(0),
                "{name}: exit {:?}: {}",
                run.code,
                run.envelope["errors"]
            );
            if *label == "--base HEAD~1" {
                assert!(
                    run.tests().contains(&"test/a.test.ts".to_string()),
                    "{name}: {:?}",
                    run.tests()
                );
            }
            check(&name, &run);
        }
    }
}

fn selects(name: &str, run: &Run, test: &str) {
    assert!(
        run.tests().contains(&test.to_string()),
        "{name}: {test} is not in {:?}: {}",
        run.tests(),
        run.stderr
    );
}

fn nothing_to_check(_: &str, _: &Run) {}

#[test]
fn a_deleted_unread_file_in_a_submodule_does_not_stop_a_run() {
    let (parent, _donor) = fixture();
    std::fs::remove_file(parent.path().join("vendor/README.md")).expect("removed");
    for_each_run(parent.path(), nothing_to_check);
}

#[test]
fn a_deleted_unimported_source_file_in_a_submodule_does_not_stop_a_run() {
    let (parent, _donor) = fixture();
    std::fs::remove_file(parent.path().join("vendor/lib/unused.ts")).expect("removed");
    for_each_run(parent.path(), nothing_to_check);
}

#[test]
fn a_file_removed_with_git_rm_in_a_submodule_does_not_stop_a_run() {
    let (parent, _donor) = fixture();
    git(
        &parent.path().join("vendor"),
        &["rm", "--quiet", "README.md"],
    );
    for_each_run(parent.path(), nothing_to_check);
}

#[test]
fn a_deleted_imported_file_in_a_submodule_selects_its_importer() {
    let (parent, _donor) = fixture();
    std::fs::remove_file(parent.path().join("vendor/lib/x.ts")).expect("removed");
    for_each_run(parent.path(), |name, run| {
        selects(name, run, "test/vendored.test.ts");
    });
}

#[test]
fn a_deleted_data_file_in_a_submodule_selects_the_test_that_reads_it() {
    let (parent, _donor) = fixture();
    std::fs::remove_file(parent.path().join("vendor/data.json")).expect("removed");
    for_each_run(parent.path(), |name, run| {
        selects(name, run, "test/reads.test.ts");
    });
}

#[test]
fn a_deleted_file_in_a_listed_submodule_directory_selects_the_test_that_lists_it() {
    let (parent, _donor) = fixture();
    std::fs::remove_file(parent.path().join("vendor/listed/two.json")).expect("removed");
    for_each_run(parent.path(), |name, run| {
        selects(name, run, "test/lists.test.ts");
    });
}

#[test]
fn a_file_of_a_new_submodule_commit_that_is_deleted_does_not_stop_a_run() {
    let (parent, _donor) = fixture();
    let vendor = parent.path().join("vendor");
    write_file(&vendor, "added.txt", "added\n");
    git(&vendor, &["add", "added.txt"]);
    git(&vendor, &["commit", "--quiet", "-m", "added"]);
    std::fs::remove_file(vendor.join("added.txt")).expect("removed");
    for_each_run(parent.path(), nothing_to_check);
}

#[test]
fn a_deleted_submodule_file_with_an_untracked_file_does_not_stop_a_run() {
    let (parent, _donor) = fixture();
    std::fs::remove_file(parent.path().join("vendor/README.md")).expect("removed");
    write_file(parent.path(), "notes.txt", "notes\n");
    for_each_run(parent.path(), nothing_to_check);
}
