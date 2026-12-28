use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

fn lockfile(pnpm_version: &str, lodash: &str) -> String {
    format!(
        "---\nlockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    configDependencies: {{}}\n    packageManagerDependencies:\n      pnpm:\n        specifier: {pnpm_version}\n        version: {pnpm_version}\n\npackages:\n\n  pnpm@{pnpm_version}:\n    resolution: {{integrity: sha512-pnpm{pnpm_version}==}}\n    hasBin: true\n\nsnapshots:\n\n  pnpm@{pnpm_version}: {{}}\n\n---\nlockfileVersion: '9.0'\n\nimporters:\n\n  .:\n    dependencies:\n      lodash:\n        specifier: ^4.17.0\n        version: {lodash}\n      react:\n        specifier: ^18.3.0\n        version: 18.3.0\n\npackages:\n\n  lodash@{lodash}:\n    resolution: {{integrity: sha512-lodash{lodash}==}}\n\n  react@18.3.0:\n    resolution: {{integrity: sha512-react==}}\n\nsnapshots:\n\n  lodash@{lodash}: {{}}\n\n  react@18.3.0: {{}}\n"
    )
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

fn repo() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "user.email", "test@test.com"]);
    git(root, &["config", "user.name", "Test"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    std::fs::write(
        root.join("package.json"),
        "{\"name\":\"demo\",\"private\":true}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("lodash.test.ts"),
        "import lodash from 'lodash';\nexport const a = lodash;\n",
    )
    .unwrap();
    std::fs::write(
        root.join("react.test.ts"),
        "import react from 'react';\nexport const b = react;\n",
    )
    .unwrap();
    std::fs::write(root.join("pnpm-lock.yaml"), lockfile("12.4.0", "4.17.20")).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "init"]);
    git(root, &["tag", "baseline"]);
    dir
}

fn commit_lockfile(root: &Path, content: String) {
    std::fs::write(root.join("pnpm-lock.yaml"), content).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "change lockfile"]);
}

fn affected(root: &Path) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_soll"))
        .args(["affected", "--base", "baseline"])
        .current_dir(root)
        .output()
        .expect("spawn soll binary");
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "soll output was not valid JSON: {e}\nstdout: {stdout}\nstderr: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn paths(envelope: &serde_json::Value) -> Vec<String> {
    envelope["data"]["files"]
        .as_array()
        .expect("files must be an array")
        .iter()
        .map(|f| {
            f["path"]
                .as_str()
                .expect("path must be a string")
                .to_string()
        })
        .collect()
}

#[test]
fn pnpm_multidoc_version_change_selects_only_the_importer_of_that_package() {
    let dir = repo();
    commit_lockfile(dir.path(), lockfile("12.4.0", "4.17.21"));

    let envelope = affected(dir.path());
    let selected = paths(&envelope);

    assert!(
        selected.iter().any(|p| p == "lodash.test.ts"),
        "{envelope:#}"
    );
    assert!(
        !selected.iter().any(|p| p == "react.test.ts"),
        "{envelope:#}"
    );
    assert_eq!(envelope["data"]["deopts"].as_array().unwrap().len(), 0);
}

#[test]
fn pnpm_multidoc_package_manager_change_deopts_to_the_workspace_with_a_reason() {
    let dir = repo();
    commit_lockfile(dir.path(), lockfile("12.5.0", "4.17.20"));

    let envelope = affected(dir.path());
    let deopts = envelope["data"]["deopts"].as_array().unwrap();

    assert_eq!(deopts.len(), 1, "{envelope:#}");
    assert_eq!(deopts[0]["scope"], "workspace");
    assert_eq!(deopts[0]["path"], "pnpm-lock.yaml");
    assert!(
        deopts[0]["reason"]
            .as_str()
            .unwrap()
            .contains("package manager"),
        "{envelope:#}"
    );
    let selected = paths(&envelope);
    assert!(selected.iter().any(|p| p == "lodash.test.ts"));
    assert!(selected.iter().any(|p| p == "react.test.ts"));
}
