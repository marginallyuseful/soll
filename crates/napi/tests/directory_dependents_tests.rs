use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use soll_core::vfs::{MemoryFs, OsFs};
use soll_graph::SelectionTask;
use soll_napi::graph_api::{BuildGraphInput, SollInner};
use tempfile::TempDir;

const READER: &str = "test/reads.test.ts";
const DIRECTORY: &str = "test/fixtures";
const WIDE_FILES: usize = 20;
const READER_SOURCE: &str =
    "import { readdirSync } from \"node:fs\";\n\nreaddirSync(\"./fixtures\");\n";

fn entry(index: usize) -> String {
    format!("{DIRECTORY}/entry-{index:02}.json")
}

fn build() -> SollInner {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", "{ \"name\": \"project\" }");
    fs.add_file("project/src/other.ts", "export const other = 1;");
    fs.add_file(&format!("project/{READER}"), READER_SOURCE);
    let mut files = vec![
        "project/src/other.ts".to_string(),
        format!("project/{READER}"),
    ];
    for index in 0..WIDE_FILES {
        let path = format!("project/{}", entry(index));
        fs.add_file(&path, "{}");
        files.push(path);
    }
    let input = BuildGraphInput {
        root: "project".to_string(),
        files,
        base_ref: None,
        config: None,
    };
    SollInner::build(input, &fs).expect("the graph builds").0
}

fn affected(inner: &SollInner, changed: &str, task: SelectionTask) -> Vec<String> {
    inner
        .get_affected_files(&[changed.to_string()], task)
        .affected_files
        .into_iter()
        .map(|file| file.path)
        .collect()
}

#[test]
fn napi_change_of_a_file_of_a_wide_directory_selects_the_reader() {
    let inner = build();
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let paths = affected(&inner, &entry(7), task);
        assert!(paths.contains(&READER.to_string()), "{task:?}: {paths:?}");
    }
}

#[test]
fn napi_change_of_a_path_without_a_node_below_a_wide_directory_selects_the_reader() {
    let inner = build();
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let paths = affected(&inner, &entry(WIDE_FILES), task);
        assert!(paths.contains(&READER.to_string()), "{task:?}: {paths:?}");
    }
}

#[test]
fn napi_change_outside_a_wide_directory_selects_no_reader() {
    let inner = build();
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let paths = affected(&inner, "src/other.ts", task);
        assert!(!paths.contains(&READER.to_string()), "{task:?}: {paths:?}");
    }
}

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

fn committed_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--quiet", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    let write = |path: &str, content: &str| {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    };
    write("package.json", "{ \"name\": \"project\" }");
    write("src/other.ts", "export const other = 1;");
    write(READER, READER_SOURCE);
    for index in 0..WIDE_FILES {
        write(&entry(index), "{}");
    }
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "-m", "fixture"]);
    dir
}

#[test]
fn napi_rebuild_keeps_the_reader_of_a_wide_directory_selected() {
    let mut fs = MemoryFs::new();
    fs.add_file("project/package.json", "{ \"name\": \"project\" }");
    fs.add_file("project/src/other.ts", "export const other = 1;");
    fs.add_file(&format!("project/{READER}"), READER_SOURCE);
    let mut files = vec![
        "project/src/other.ts".to_string(),
        format!("project/{READER}"),
    ];
    for index in 0..WIDE_FILES {
        let path = format!("project/{}", entry(index));
        fs.add_file(&path, "{}");
        files.push(path);
    }
    let input = BuildGraphInput {
        root: "project".to_string(),
        files,
        base_ref: None,
        config: None,
    };
    let (mut inner, _) = SollInner::build(input, &fs).expect("the graph builds");
    fs.add_file("project/src/other.ts", "export const other = 2;");
    inner.rebuild(vec![PathBuf::from("project/src/other.ts")], &fs);
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let paths = affected(&inner, &entry(7), task);
        assert!(paths.contains(&READER.to_string()), "{task:?}: {paths:?}");
    }
}

#[test]
fn napi_deleted_file_of_a_wide_directory_selects_the_reader() {
    let dir = committed_repo();
    let root = dir.path();
    git(root, &["rm", "--quiet", &entry(7)]);
    let input = BuildGraphInput {
        root: root.to_string_lossy().into_owned(),
        files: Vec::new(),
        base_ref: None,
        config: None,
    };
    let (inner, _) = SollInner::build(input, &OsFs).expect("the graph builds");
    for task in [SelectionTask::Test, SelectionTask::Typecheck] {
        let paths = affected(&inner, &entry(7), task);
        assert!(paths.contains(&READER.to_string()), "{task:?}: {paths:?}");
    }
}
