use std::process::Command;

use tempfile::TempDir;

fn run_in_repository_with_config(config: &str) -> std::process::Output {
    let repository = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).expect("a directory");
    std::fs::write(repository.path().join("soll.toml"), config).expect("soll.toml");
    let init = Command::new("git")
        .args(["init", "-q"])
        .current_dir(repository.path())
        .status()
        .expect("git runs");
    assert!(init.success());
    Command::new(env!("CARGO_BIN_EXE_cargo-nextest-soll"))
        .args(["--changed", "src/lib.rs"])
        .current_dir(repository.path())
        .output()
        .expect("spawn cargo-nextest-soll")
}

#[test]
fn a_broken_soll_toml_prints_the_error_and_exits_1() {
    let output = run_in_repository_with_config("[resolve]\nbogus = 1\n");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("line 2, column 1"), "{stderr}");
    assert!(stderr.contains("unknown field `bogus`"), "{stderr}");
}
