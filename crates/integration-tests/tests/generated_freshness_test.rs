//! End-to-end integration test for the generated file freshness feature.
//!
//! Exercises the complete round-trip workflow:
//!
//! 1. Configure generated files via `soll.toml`
//! 2. Check (unstamped) — `soll check generated` reports unstamped files
//! 3. Stamp — `soll config generated --write` embeds `@soll-generated` headers
//! 4. Check (fresh) — `soll check generated --strict` succeeds
//! 5. Modify a source file — invalidate the input hash
//! 6. Check (stale) — `soll check generated --strict` fails with non-zero exit
//!
//! This test runs the `soll` binary as a subprocess in a temporary git
//! repository, validating the CLI contract and JSON output format.

use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

// ── Helpers ──────────────────────────────────────────────────────────────────

/// Locates the compiled `soll` binary.
///
/// The binary lives in the same directory as the integration test executable
/// because cargo puts all binaries and test binaries under the same
/// `target/<profile>/deps` (or `target/<profile>/`) directory tree.  We walk
/// up from the test executable path until we find the `soll` binary.
fn soll_bin() -> PathBuf {
    // The test executable is somewhere under `target/debug/deps/` (or
    // `target/release/deps/`).  The `soll` binary is in `target/debug/`
    // (one level up from `deps/`).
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
        "could not find `soll` binary near test executable {}",
        test_exe.display()
    );
}

/// Runs a git command in the given directory, panicking on failure.
///
/// Sets author/committer env vars so git works in a bare tempdir that has
/// no global user config.
fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Runs the `soll` binary with the given arguments in the given directory.
///
/// Returns `(exit_code, stdout, stderr)`.  Does **not** assert success — the
/// caller decides whether to expect success or failure.
///
/// Automatically appends `--no-cache` to subcommands that support it
/// (`check`, `config`, `affected`, `inspect`) so the test is hermetic and
/// not affected by cross-run cache interactions.
fn soll(root: &Path, args: &[&str]) -> (i32, String, String) {
    let bin = soll_bin();

    // Build the argument list, inserting --no-cache after the subcommand
    // for commands that support it.
    let mut full_args: Vec<&str> = args.to_vec();
    let supports_no_cache = matches!(
        args.first().copied(),
        Some("check") | Some("config") | Some("affected") | Some("inspect")
    );
    if supports_no_cache {
        full_args.push("--no-cache");
    }

    let output = Command::new(&bin)
        .args(&full_args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|e| panic!("soll {}: {e}", full_args.join(" ")));

    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    (code, stdout, stderr)
}

/// Creates a temporary workspace with source files, a dist file, and a
/// `soll.toml` configuring the generated plugin.
///
/// The workspace layout:
///
/// ```text
/// src/index.ts       — imports from ./dep
/// src/dep.ts         — exports a constant
/// dist/index.js      — generated output (initially unstamped)
/// soll.toml          — configures [plugins.generated]
/// ```
///
/// Returns the `TempDir` handle (dropping it cleans up the directory).
fn setup_workspace() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();

    // Create source files.
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/index.ts"),
        "import { foo } from './dep';\nexport { foo };\n",
    )
    .unwrap();
    std::fs::write(root.join("src/dep.ts"), "export const foo = 42;\n").unwrap();

    // Create the dist directory and an unstamped output file.
    std::fs::create_dir_all(root.join("dist")).unwrap();
    std::fs::write(
        root.join("dist/index.js"),
        "\"use strict\";\nObject.defineProperty(exports, \"foo\", { value: 42 });\n",
    )
    .unwrap();

    // Write soll.toml with the generated plugin config.
    std::fs::write(
        root.join("soll.toml"),
        r#"[plugins.generated]
files = ["dist/index.js"]
"#,
    )
    .unwrap();

    // Initialize a git repo and make an initial commit.
    git(root, &["init", "--initial-branch=main"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "initial commit"]);

    dir
}

// ── Test ─────────────────────────────────────────────────────────────────────

/// Full round-trip: configure → check (unstamped) → stamp → check (fresh) →
/// modify source → check (stale).
///
/// This is the capstone integration test for the generated file freshness
/// feature.  It exercises every CLI entry point involved in the workflow and
/// validates the JSON output at each step.
#[test]
fn generated_freshness_full_round_trip() {
    let dir = setup_workspace();
    let root = dir.path();

    // ── Step 1: Check unstamped ──────────────────────────────────────────
    // The dist file has no @soll-generated header yet, so it should appear
    // in the `unstamped` list.
    let (code, stdout, stderr) = soll(root, &["check", "generated"]);
    assert_eq!(
        code, 0,
        "check generated (unstamped, no --strict) should succeed.\nstdout: {stdout}\nstderr: {stderr}"
    );

    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("invalid JSON from check: {e}\nstdout: {stdout}"));

    let data = &envelope["data"];
    let unstamped = data["unstamped"]
        .as_array()
        .expect("data.unstamped should be an array");
    let stale = data["stale"]
        .as_array()
        .expect("data.stale should be an array");

    assert!(
        !unstamped.is_empty(),
        "expected unstamped list to be non-empty before stamping, got: {data}"
    );
    assert!(
        stale.is_empty(),
        "expected stale list to be empty before stamping, got: {data}"
    );

    // ── Step 2: Stamp ────────────────────────────────────────────────────
    // Run `soll config generated --write --source src/index.ts` to embed the header.
    // The --source flag is needed for initial stamping (no existing header).
    let (code, stdout, stderr) = soll(
        root,
        &["config", "generated", "--write", "--source", "src/index.ts"],
    );
    assert_eq!(
        code, 0,
        "config generated --write should succeed.\nstdout: {stdout}\nstderr: {stderr}"
    );

    // Verify the dist file now contains the @soll-generated header.
    let dist_content =
        std::fs::read_to_string(root.join("dist/index.js")).expect("read stamped dist file");
    assert!(
        dist_content.contains("@soll-generated"),
        "stamped dist file should contain @soll-generated header"
    );
    assert!(
        dist_content.contains("@soll-hash"),
        "stamped dist file should contain @soll-hash line"
    );

    // ── Step 3: Commit the stamped file ──────────────────────────────────
    // soll reads content from the git index / working tree, so commit the
    // stamped dist file so it's visible to subsequent checks.
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "stamp generated files"]);

    // ── Step 4: Check fresh ──────────────────────────────────────────────
    // After stamping + committing, the file should be fresh.
    let (code, stdout, stderr) = soll(root, &["check", "generated", "--strict"]);
    assert_eq!(
        code, 0,
        "check generated --strict (fresh) should succeed.\nstdout: {stdout}\nstderr: {stderr}"
    );

    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("invalid JSON from fresh check: {e}\nstdout: {stdout}"));

    let data = &envelope["data"];
    let stale = data["stale"]
        .as_array()
        .expect("data.stale should be an array");
    let fresh = data["fresh"]
        .as_array()
        .expect("data.fresh should be an array");

    assert!(
        stale.is_empty(),
        "expected stale list to be empty after stamping, got: {data}"
    );
    assert!(
        !fresh.is_empty(),
        "expected fresh list to be non-empty after stamping, got: {data}"
    );

    // ── Step 5: Modify source ────────────────────────────────────────────
    // Change the content of dep.ts so the input hash changes.
    std::fs::write(root.join("src/dep.ts"), "export const foo = 99;\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", "modify dep.ts"]);

    // ── Step 6: Check stale ──────────────────────────────────────────────
    // The source changed but the dist file was not re-stamped, so it should
    // be stale and --strict should exit non-zero.
    let (code, stdout, _stderr) = soll(root, &["check", "generated", "--strict"]);
    assert_ne!(
        code, 0,
        "check generated --strict should fail when dist is stale.\nstdout: {stdout}"
    );

    let envelope: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("invalid JSON from stale check: {e}\nstdout: {stdout}"));

    let data = &envelope["data"];
    let stale = data["stale"]
        .as_array()
        .expect("data.stale should be an array");

    assert!(
        !stale.is_empty(),
        "expected stale list to be non-empty after modifying source, got: {data}"
    );

    eprintln!("[generated_freshness_full_round_trip] PASS — all 6 steps verified");
}
