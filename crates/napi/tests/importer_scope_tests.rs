use std::fs;
use std::path::Path;
use std::process::Command;

use soll_core::vfs::OsFs;
use soll_napi::graph_api::{BuildGraphInput, SollInner};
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

fn write(root: &Path, path: &str, content: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

const EMPTY_IMPORTER: &str = " {}\n";
const LEFT_PAD_IMPORTER: &str =
    "\n    dependencies:\n      left-pad:\n        specifier: ^1.3.0\n        version: 1.3.0\n";
const SOURCES: [&str; 3] = [
    "packages/a/pad.ts",
    "packages/a/plain.ts",
    "packages/b/pad.ts",
];

fn lockfile(importer_a: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\n\nimporters:\n\n  packages/a:{importer_a}\n  packages/b:{LEFT_PAD_IMPORTER}\npackages:\n\n  left-pad@1.3.0:\n    resolution: {{integrity: sha512-leftpad==}}\n\nsnapshots:\n\n  left-pad@1.3.0: {{}}\n"
    )
}

fn init_repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    write(
        root,
        "package.json",
        "{\"name\":\"demo-root\",\"private\":true}\n",
    );
    write(root, "packages/a/package.json", "{\"name\":\"@demo/a\"}\n");
    write(root, "packages/b/package.json", "{\"name\":\"@demo/b\"}\n");
    write(
        root,
        "packages/a/pad.ts",
        "import leftPad from 'left-pad';\nexport const pad = leftPad;\n",
    );
    write(root, "packages/a/plain.ts", "export const plain = 1;\n");
    write(
        root,
        "packages/b/pad.ts",
        "import leftPad from 'left-pad';\nexport const pad = leftPad;\n",
    );
    write(root, "pnpm-lock.yaml", &lockfile(EMPTY_IMPORTER));
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    write(root, "pnpm-lock.yaml", &lockfile(LEFT_PAD_IMPORTER));
    dir
}

fn source_files(root: &Path) -> Vec<String> {
    SOURCES
        .iter()
        .map(|path| root.join(path).to_string_lossy().to_string())
        .collect()
}

#[test]
fn napi_importer_only_lockfile_change_selects_the_importer_files_that_use_the_name() {
    let dir = init_repo();
    let root = dir.path();
    let input = BuildGraphInput {
        root: root.to_string_lossy().to_string(),
        files: source_files(root),
        base_ref: None,
        config: None,
    };
    let (scope, _result) = SollInner::build(input, &OsFs).expect("the graph builds");

    let result = scope.get_affected_files(
        &["pnpm-lock.yaml".to_string()],
        soll_graph::SelectionTask::default(),
    );

    let paths: Vec<&str> = result
        .affected_files
        .iter()
        .map(|f| f.path.as_str())
        .collect();
    assert!(paths.contains(&"packages/a/pad.ts"), "{paths:?}");
    assert!(!paths.contains(&"packages/a/plain.ts"), "{paths:?}");
    assert!(!paths.contains(&"packages/b/pad.ts"), "{paths:?}");
}
