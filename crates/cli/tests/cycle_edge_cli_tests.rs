//! An edge inside a dependency cycle changes the packages that import the
//! cycle. The change comes with a change of an unrelated package, so the
//! workspace deopt does not apply.

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

type Entries<'a> = &'a [(&'a str, &'a str, &'a [(&'a str, &'a str)])];

fn lock(entries: Entries) -> String {
    let mut out = "lockfileVersion: '9.0'\n\npackages:\n".to_string();
    for (key, integrity, _) in entries {
        out.push_str(&format!(
            "  {key}:\n    resolution: {{integrity: sha512-{integrity}==}}\n"
        ));
    }
    out.push_str("\nsnapshots:\n");
    for (key, _, deps) in entries {
        if deps.is_empty() {
            out.push_str(&format!("  {key}: {{}}\n"));
            continue;
        }
        out.push_str(&format!("  {key}:\n    dependencies:\n"));
        for (name, version) in *deps {
            out.push_str(&format!("      {name}: {version}\n"));
        }
    }
    out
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

/// Cycle x -> y -> z -> x, with `z -> y` added when `edge` is set.
fn cycle(edge: bool, other: &str) -> String {
    let z: &[(&str, &str)] = if edge {
        &[("x", "1.0.0"), ("y", "1.0.0")]
    } else {
        &[("x", "1.0.0")]
    };
    lock(&[
        ("x@1.0.0", "xa", &[("y", "1.0.0"), ("lib", "1.0.0")]),
        ("y@1.0.0", "ya", &[("z", "1.0.0")]),
        ("z@1.0.0", "za", z),
        ("lib@1.0.0", "liba", &[]),
        ("other@1.0.0", other, &[]),
    ])
}

#[test]
fn cycle_edge_added_with_unrelated_change_selects_the_dependents() {
    let dir = repo(&["x", "other", "none"], &cycle(false, "oa"));
    let got = selected_apps(dir.path(), &cycle(true, "ob"));
    assert_eq!(got, ["other", "x"], "edge z -> y added inside the cycle");
}

#[test]
fn cycle_edge_removed_with_unrelated_change_selects_the_dependents() {
    let dir = repo(&["x", "other", "none"], &cycle(true, "oa"));
    let got = selected_apps(dir.path(), &cycle(false, "ob"));
    assert_eq!(got, ["other", "x"], "edge z -> y removed inside the cycle");
}

/// Two versions of `a` in one cycle. `c -> a` moves from 1.0.0 to 2.0.0.
fn instances(c_uses: &str, other: &str) -> String {
    lock(&[
        ("a@1.0.0", "a1", &[("b", "1.0.0")]),
        ("a@2.0.0", "a2", &[("c", "1.0.0"), ("d", "1.0.0")]),
        ("b@1.0.0", "ba", &[("a", "2.0.0")]),
        ("c@1.0.0", "ca", &[("a", c_uses)]),
        ("d@1.0.0", "da", &[("a", "1.0.0")]),
        ("other@1.0.0", other, &[]),
    ])
}

#[test]
fn edge_moved_between_two_instances_selects_the_dependents() {
    let dir = repo(&["c", "other", "none"], &instances("1.0.0", "oa"));
    let got = selected_apps(dir.path(), &instances("2.0.0", "ob"));
    assert_eq!(got, ["c", "other"], "c now imports a@2.0.0");
}
