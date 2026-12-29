#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .expect("spawn git");
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn package(name: &str, dependencies: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n{dependencies}"
    )
}

fn origin(dir: &Path) -> PathBuf {
    let origin = dir.join("origin");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "--initial-branch=main"]);
    git(&origin, &["config", "commit.gpgsign", "false"]);
    git(&origin, &["config", "uploadpack.allowFilter", "true"]);
    git(
        &origin,
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
    std::fs::write(
        origin.join("Cargo.toml"),
        "[workspace]\nmembers = [\"x\", \"y\", \"z\"]\nresolver = \"2\"\n",
    )
    .unwrap();
    for member in ["x/src", "x/tests", "y/src", "z/src"] {
        std::fs::create_dir_all(origin.join(member)).unwrap();
    }
    std::fs::write(origin.join("x/src/lib.rs"), "#[test]\nfn tx() {}\n").unwrap();
    std::fs::write(origin.join("x/tests/t.rs"), "#[test]\nfn t() {}\n").unwrap();
    std::fs::write(origin.join("y/src/lib.rs"), "#[test]\nfn ty() {}\n").unwrap();
    std::fs::write(origin.join("z/src/lib.rs"), "#[test]\nfn tz() {}\n").unwrap();
    std::fs::write(
        origin.join("x/Cargo.toml"),
        package("x", "y = { path = \"../y\" }\n"),
    )
    .unwrap();
    std::fs::write(origin.join("y/Cargo.toml"), package("y", "")).unwrap();
    std::fs::write(origin.join("z/Cargo.toml"), package("z", "")).unwrap();
    git(&origin, &["add", "-A"]);
    git(&origin, &["commit", "-m", "base"]);
    std::fs::write(origin.join("y/Cargo.toml"), package("yy", "")).unwrap();
    std::fs::write(origin.join("y/src/lib.rs"), "#[test]\nfn ty2() {}\n").unwrap();
    git(
        &origin,
        &["commit", "-a", "-m", "rename y and edit its source"],
    );
    origin
}

fn run_in_blobless_clone(changed: &[&str]) -> Output {
    let dir = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let origin = origin(dir.path());
    let url = format!("file://{}", origin.display());
    git(
        dir.path(),
        &["clone", "-q", "--filter=blob:none", &url, "clone"],
    );
    let clone = dir.path().join("clone");
    git(&clone, &["remote", "set-url", "origin", "../removed"]);
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let fake_cargo = bin.join("cargo");
    std::fs::write(&fake_cargo, "#!/bin/sh\necho \"fake-cargo $*\"\n").expect("fake cargo");
    std::fs::set_permissions(&fake_cargo, std::fs::Permissions::from_mode(0o755))
        .expect("executable");
    let search_path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"));
    command.args(["--base", "HEAD~1"]);
    for path in changed {
        command.args(["--changed", path]);
    }
    command
        .env("PATH", search_path)
        .current_dir(&clone)
        .output()
        .expect("spawn cargo-nextest-soll")
}

fn assert_runs_every_package(output: &Output) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("BASE_BLOB_UNREADABLE"),
        "stderr: {stderr}\nstdout: {stdout}"
    );
    for name in ["x", "yy", "z"] {
        assert!(
            !stdout.contains(" -E ") || stdout.contains(&format!("package({name})")),
            "package {name} is lost\nstderr: {stderr}\nstdout: {stdout}"
        );
    }
}

#[test]
fn an_unreadable_manifest_base_runs_every_package() {
    assert_runs_every_package(&run_in_blobless_clone(&["y/Cargo.toml"]));
}

#[test]
fn an_unreadable_manifest_base_with_a_changed_source_runs_every_package() {
    assert_runs_every_package(&run_in_blobless_clone(&["y/Cargo.toml", "y/src/lib.rs"]));
}
