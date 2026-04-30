//! End-to-end integration test for `soll strip`. Sets up a temp git repo,
//! commits a TS file, modifies it, then runs the binary and asserts on stdout.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Locates the compiled `soll` binary.
///
/// Prefers the `CARGO_BIN_EXE_soll` environment variable that cargo sets when
/// the binary target is reachable from this test crate.  Falls back to walking
/// up from the test executable path — the same approach used by
/// `generated_freshness_test.rs` — which works correctly in git worktrees
/// where the shared `target/` directory lives outside the worktree tree.
fn cargo_bin_soll() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_soll") {
        return PathBuf::from(p);
    }

    // The test executable is somewhere under `target/<profile>/deps/`.
    // The `soll` binary lives in `target/<profile>/` (one level up).
    let test_exe = std::env::current_exe().expect("cannot determine test executable path");
    let mut dir = test_exe
        .parent()
        .expect("test executable has no parent directory")
        .to_path_buf();

    // Walk up at most 3 levels looking for the `soll` binary.
    for _ in 0..3 {
        let candidate = dir.join("soll");
        if candidate.is_file() {
            return candidate;
        }
        dir = match dir.parent() {
            Some(p) => p.to_path_buf(),
            None => break,
        };
    }

    panic!(
        "could not find `soll` binary near test executable {} — run `cargo build --bin soll` first",
        test_exe.display()
    );
}

#[test]
fn strip_subcommand_returns_before_bytes_for_quote_only_change() {
    let tmp = tempdir();
    run(&tmp, &["git", "init", "-q"]);
    run(&tmp, &["git", "config", "user.email", "test@example.com"]);
    run(&tmp, &["git", "config", "user.name", "Test"]);
    // Disable any inherited signing config (e.g. global 1Password / GPG hooks)
    // so the test commit succeeds in any contributor's environment.
    run(&tmp, &["git", "config", "commit.gpgsign", "false"]);
    run(&tmp, &["git", "config", "tag.gpgsign", "false"]);

    fs::write(tmp.join("file.ts"), b"const x = 'hi';\n").unwrap();
    run(&tmp, &["git", "add", "file.ts"]);
    run(&tmp, &["git", "commit", "-q", "-m", "init"]);

    fs::write(tmp.join("file.ts"), b"const x = \"hi\";\n").unwrap();

    let bin = cargo_bin_soll();
    assert!(
        bin.exists(),
        "soll binary not found at {bin:?} — run `cargo build --bin soll` first"
    );

    let output = Command::new(&bin)
        .args(["strip", "file.ts"])
        .current_dir(&tmp)
        .output()
        .expect("run soll strip");
    assert!(
        output.status.success(),
        "soll strip exited non-zero. stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"const x = 'hi';\n",
        "expected before-style quotes preserved; stdout was {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
}

/// Regression: invoking `soll strip` with an **absolute** path must resolve
/// the before-source from the file's enclosing repo, regardless of cwd.
///
/// Before the fix to `strip_cmd::git_show`, the CLI ran `git show` from its
/// own cwd and passed the absolute path verbatim as `<ref>:<path>`. Both git
/// invocations failed silently (treated as `GitMiss` ⇒ empty before), so the
/// pipeline emitted the after bytes verbatim — defeating the headline
/// "pure formatter ⇒ before bytes" contract for any caller using absolute paths.
#[test]
fn strip_subcommand_handles_absolute_path_from_outside_cwd() {
    let tmp = tempdir();
    run(&tmp, &["git", "init", "-q"]);
    run(&tmp, &["git", "config", "user.email", "test@example.com"]);
    run(&tmp, &["git", "config", "user.name", "Test"]);
    run(&tmp, &["git", "config", "commit.gpgsign", "false"]);
    run(&tmp, &["git", "config", "tag.gpgsign", "false"]);

    fs::write(tmp.join("file.ts"), b"const x = 'hi';\n").unwrap();
    run(&tmp, &["git", "add", "file.ts"]);
    run(&tmp, &["git", "commit", "-q", "-m", "init"]);

    fs::write(tmp.join("file.ts"), b"const x = \"hi\";\n").unwrap();

    let bin = cargo_bin_soll();
    assert!(
        bin.exists(),
        "soll binary not found at {bin:?} — run `cargo build --bin soll` first"
    );

    // Run from a cwd OUTSIDE the test repo, with the file given as an
    // absolute path. This is the failure mode the user hit.
    let outside_cwd = std::env::temp_dir();
    let abs_path = tmp.join("file.ts");
    let output = Command::new(&bin)
        .args(["strip", abs_path.to_str().unwrap()])
        .current_dir(&outside_cwd)
        .output()
        .expect("run soll strip");
    assert!(
        output.status.success(),
        "soll strip exited non-zero. stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"const x = 'hi';\n",
        "expected before-style quotes preserved (formatter-only change should round-trip to before bytes); stdout was {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
}

fn run(dir: &Path, args: &[&str]) {
    let status = Command::new(args[0])
        .args(&args[1..])
        .current_dir(dir)
        .status()
        .unwrap_or_else(|e| panic!("failed to run {args:?}: {e}"));
    assert!(status.success(), "{args:?} failed in {dir:?}");
}

fn tempdir() -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "soll-strip-it-{}-{}",
        std::process::id(),
        nano_random()
    ));
    fs::create_dir_all(&base).unwrap();
    base
}

fn nano_random() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as u64
}
