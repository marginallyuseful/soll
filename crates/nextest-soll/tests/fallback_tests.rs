#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use tempfile::TempDir;

fn run_with_fake_cargo(config: &str) -> std::process::Output {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    std::fs::write(repository.path().join("soll.toml"), config).expect("soll.toml");
    let init = Command::new("git")
        .args(["init", "-q"])
        .current_dir(repository.path())
        .status()
        .expect("git runs");
    assert!(init.success());

    let bin = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    let fake_cargo = bin.path().join("cargo");
    std::fs::write(&fake_cargo, "#!/bin/sh\necho \"fake-cargo $*\"\n").expect("fake cargo");
    std::fs::set_permissions(&fake_cargo, std::fs::Permissions::from_mode(0o755))
        .expect("executable");
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );

    Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"))
        .args(["--changed", "src/lib.rs"])
        .env("PATH", path)
        .current_dir(repository.path())
        .output()
        .expect("spawn cargo-nextest-soll")
}

#[test]
fn a_plugin_config_error_falls_back_to_the_full_suite() {
    let output = run_with_fake_cargo("[plugins.ts-cycles]\npaths = [\"[unclosed\"]\n");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("falling back to full suite"), "{stderr}");
    assert_eq!(
        stdout.trim(),
        "fake-cargo nextest run --workspace",
        "{stdout}"
    );
}
