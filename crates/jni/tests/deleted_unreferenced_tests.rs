use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use soll_core::vfs::OsFs;
use soll_jni::SollJni;
use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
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

const FILES: &[(&str, &[u8])] = &[
    ("soll.toml", b"[resolve]\nfile-relative = true\n"),
    ("README.md", b"# fixture\n"),
    ("docs/guide.md", b"# guide\n"),
    ("docs/logo.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
    ("config/unused.yaml", b"key: value\n"),
    ("packages/lib/package.json", b"{\"name\":\"@fx/lib\"}\n"),
    ("packages/lib/README.md", b"# lib\n"),
    ("src/b.ts", b"export const x = 1;\n"),
    (
        "src/a.ts",
        b"import { x } from \"./b.js\";\nexport const y = x;\n",
    ),
    (
        "test/a.test.ts",
        b"import { y } from \"../src/a.js\";\nconsole.log(y);\n",
    ),
];

const NEVER_IN_GRAPH: &[&str] = &[
    "README.md",
    "docs/guide.md",
    "docs/logo.png",
    "config/unused.yaml",
    "packages/lib/README.md",
];

const SOURCES: &[&str] = &["src/a.ts", "src/b.ts", "test/a.test.ts"];

fn pull_request_branch() -> TempDir {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    for (path, content) in FILES {
        let full = repository.path().join(path);
        std::fs::create_dir_all(full.parent().expect("a parent")).expect("directories");
        std::fs::write(full, content).expect("a fixture file");
    }
    git(
        repository.path(),
        &["init", "--quiet", "--initial-branch", "main"],
    );
    git(repository.path(), &["add", "--all"]);
    git(repository.path(), &["commit", "--quiet", "-m", "fixture"]);
    git(repository.path(), &["checkout", "--quiet", "-b", "pr"]);
    repository
}

fn build(repository: &TempDir) -> SollJni {
    let sources: Vec<String> = SOURCES
        .iter()
        .filter(|path| repository.path().join(path).exists())
        .map(|path| repository.path().join(path).to_string_lossy().into_owned())
        .collect();
    SollJni::build(&repository.path().to_string_lossy(), &sources, &OsFs)
        .expect("the graph builds")
        .0
}

fn affected(inner: &SollJni, changed: &str) -> BTreeSet<String> {
    inner
        .get_affected_files(&[changed.to_string()], soll_graph::SelectionTask::Test)
        .affected_files
        .into_iter()
        .map(|file| file.path)
        .collect()
}

fn selected_tests(inner: &SollJni, changed: &str) -> Vec<String> {
    inner
        .get_affected_tests(&[changed.to_string()], &["test/a.test.ts".to_string()])
        .affected_tests
}

fn assert_selects_nothing(repository: &TempDir) {
    let inner = build(repository);
    for path in NEVER_IN_GRAPH {
        assert_eq!(affected(&inner, path), BTreeSet::new(), "files for {path}");
        assert_eq!(
            selected_tests(&inner, path),
            Vec::<String>::new(),
            "tests for {path}"
        );
    }
}

#[test]
fn a_committed_deletion_of_a_path_that_was_never_in_the_graph_selects_nothing() {
    let repository = pull_request_branch();
    for path in NEVER_IN_GRAPH {
        git(repository.path(), &["rm", "--quiet", path]);
    }
    git(repository.path(), &["commit", "--quiet", "-m", "delete"]);
    assert_selects_nothing(&repository);
}

#[test]
fn a_staged_deletion_of_a_path_that_was_never_in_the_graph_selects_nothing() {
    let repository = pull_request_branch();
    for path in NEVER_IN_GRAPH {
        git(repository.path(), &["rm", "--quiet", path]);
    }
    assert_selects_nothing(&repository);
}

#[test]
fn an_unstaged_deletion_of_a_path_that_was_never_in_the_graph_selects_nothing() {
    let repository = pull_request_branch();
    for path in NEVER_IN_GRAPH {
        std::fs::remove_file(repository.path().join(path)).expect("a deletion");
    }
    assert_selects_nothing(&repository);
}

#[test]
fn a_mistyped_path_that_never_existed_does_not_select_nothing() {
    let repository = pull_request_branch();
    let inner = build(&repository);
    assert_ne!(affected(&inner, "docs/gide.md"), BTreeSet::new());
    assert_ne!(selected_tests(&inner, "docs/gide.md"), Vec::<String>::new());
}

#[test]
fn a_committed_deletion_of_a_file_with_an_importer_selects_the_importers() {
    let repository = pull_request_branch();
    git(repository.path(), &["rm", "--quiet", "src/b.ts"]);
    git(repository.path(), &["commit", "--quiet", "-m", "delete"]);
    let inner = build(&repository);
    let expected: BTreeSet<String> = ["src/a.ts", "test/a.test.ts"]
        .iter()
        .map(|path| (*path).to_string())
        .collect();
    assert_eq!(affected(&inner, "src/b.ts"), expected);
}
