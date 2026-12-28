//! An edge between two peer instances of one package changes the packages
//! that import the dependent. The change comes with a change of an unrelated
//! package, so the workspace deopt does not apply.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

/// Instance keys with the peer suffix in `packages:`.
fn in_packages(target: &str, other: &str, c_int: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\npackages:\n  a@1.0.0(b@1.0.0):\n    resolution: {{integrity: sha512-aba==}}\n    dependencies:\n      b: 1.0.0\n  a@1.0.0(c@1.0.0):\n    resolution: {{integrity: sha512-aba==}}\n    dependencies:\n      c: 1.0.0\n  b@1.0.0:\n    resolution: {{integrity: sha512-ba==}}\n  c@1.0.0:\n    resolution: {{integrity: sha512-{c_int}==}}\n  d@1.0.0:\n    resolution: {{integrity: sha512-da==}}\n    dependencies:\n      a: {target}\n  other@1.0.0:\n    resolution: {{integrity: sha512-{other}==}}\n"
    )
}

/// Real lockfileVersion 9 form: one `packages:` entry, peer instances in `snapshots:`.
fn in_snapshots(target: &str, other: &str, c_int: &str) -> String {
    format!(
        "lockfileVersion: '9.0'\npackages:\n  a@1.0.0:\n    resolution: {{integrity: sha512-aba==}}\n  b@1.0.0:\n    resolution: {{integrity: sha512-ba==}}\n  c@1.0.0:\n    resolution: {{integrity: sha512-{c_int}==}}\n  d@1.0.0:\n    resolution: {{integrity: sha512-da==}}\n  other@1.0.0:\n    resolution: {{integrity: sha512-{other}==}}\n\nsnapshots:\n  a@1.0.0(b@1.0.0):\n    dependencies:\n      b: 1.0.0\n  a@1.0.0(c@1.0.0):\n    dependencies:\n      c: 1.0.0\n  b@1.0.0: {{}}\n  c@1.0.0: {{}}\n  d@1.0.0:\n    dependencies:\n      a: {target}\n  other@1.0.0: {{}}\n"
    )
}

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {}", args.join(" "));
}

fn repo(apps: &[&str], old_lock: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::write(root.join("pnpm-lock.yaml"), old_lock).unwrap();
    for app in apps {
        let import = if *app == "none" {
            String::new()
        } else {
            format!("import '{app}';\n")
        };
        let files = [
            (
                format!("app-{app}/src/m.ts"),
                format!("{import}export const v = 1;\n"),
            ),
            (
                format!("app-{app}/src/m.test.ts"),
                "import { v } from './m';\nexport const t = v;\n".to_string(),
            ),
        ];
        for (path, content) in files {
            let file = root.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    dir
}

/// Apps with a selected test file after the lockfile changes.
fn selected_apps(root: &Path, new_lock: &str) -> Vec<String> {
    std::fs::write(root.join("pnpm-lock.yaml"), new_lock).unwrap();
    git(root, &["commit", "-am", "change"]);
    let out = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args([
            "affected",
            "--task",
            "test",
            "--base",
            "HEAD~1",
            "--no-cache",
        ])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success());
    let envelope: Value = serde_json::from_slice(&out.stdout).unwrap();
    let mut apps: Vec<String> = envelope["data"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .filter(|p| p.ends_with("/src/m.test.ts"))
        .map(|p| {
            p.split('/')
                .next()
                .unwrap()
                .trim_start_matches("app-")
                .to_string()
        })
        .collect();
    apps.sort();
    apps
}

type Form = fn(&str, &str, &str) -> String;

const FORMS: [(&str, Form); 2] = [("packages", in_packages), ("snapshots", in_snapshots)];

const APPS: [&str; 4] = ["a", "d", "other", "none"];

#[test]
fn peer_edge_move_with_unrelated_change_selects_the_dependent() {
    for (form, lock) in FORMS {
        let dir = repo(&APPS, &lock("1.0.0(b@1.0.0)", "oa", "ca"));
        let got = selected_apps(dir.path(), &lock("1.0.0(c@1.0.0)", "ob", "ca"));
        assert_eq!(got, ["d", "other"], "{form}: d moved to the peer c");
    }
}
