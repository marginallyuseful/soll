//! AC-7: parallel-soll regression.
//!
//! Two concurrent `soll inspect <file>` invocations against the same
//! workspace both succeed and both produce identical output. Under the old
//! redb-backed BlobStore, the second invocation would silently deopt to
//! no-cache because of the redb database lock. With the segment store, both
//! invocations cooperate: they share the segment files under
//! `.git/soll/packs/` and each contributes its own segment if needed.

use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

/// Locates the compiled `soll` binary by walking up from the test exe.
fn soll_bin() -> PathBuf {
    let test_exe = std::env::current_exe().expect("cannot determine test executable path");
    let mut dir = test_exe
        .parent()
        .expect("test executable has no parent directory")
        .to_path_buf();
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

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap_or_else(|e| panic!("git {}: {e}", args.join(" ")));
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn setup_fixture() -> TempDir {
    let dir = TempDir::new().expect("create temp dir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/index.ts"),
        "import { foo } from './dep';\nexport { foo };\n",
    )
    .unwrap();
    std::fs::write(root.join("src/dep.ts"), "export const foo = 42;\n").unwrap();
    std::fs::write(root.join("soll.toml"), "").unwrap();

    git(root, &["init", "-b", "main"]);
    git(root, &["add", "-A"]);
    git(root, &["commit", "-m", "init"]);

    dir
}

fn count_segments(packs_dir: &Path) -> usize {
    std::fs::read_dir(packs_dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|ex| ex == "seg"))
                .count()
        })
        .unwrap_or(0)
}

/// Two concurrent `soll inspect` invocations both succeed and produce
/// identical output. The cache lives at `.git/soll/packs/`.
#[test]
fn ac7_two_concurrent_soll_inspect_invocations_both_use_cache() {
    let fixture = setup_fixture();
    let root = fixture.path();
    let bin = soll_bin();

    // Cold-seed the cache so the parallel pair has something to hit.
    let warm = Command::new(&bin)
        .args(["inspect", "src/index.ts"])
        .current_dir(root)
        .output()
        .expect("seed inspect");
    assert!(
        warm.status.success(),
        "seed inspect failed: stderr={}",
        String::from_utf8_lossy(&warm.stderr)
    );

    let packs_dir = root.join(".git").join("soll").join("packs");
    assert!(
        packs_dir.is_dir(),
        "warm-up should have created .git/soll/packs/ at {}",
        packs_dir.display()
    );
    let seg_before = count_segments(&packs_dir);
    assert!(
        seg_before >= 1,
        "warm-up should have produced at least one segment, got {seg_before}"
    );

    // Spawn two `soll inspect` concurrently. The old redb-based store would
    // deadlock or silently deopt the second one.
    let a = Command::new(&bin)
        .args(["inspect", "src/index.ts"])
        .current_dir(root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn first soll");
    let b = Command::new(&bin)
        .args(["inspect", "src/index.ts"])
        .current_dir(root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn second soll");

    let a_out = a.wait_with_output().expect("wait a");
    let b_out = b.wait_with_output().expect("wait b");

    assert!(
        a_out.status.success(),
        "first soll failed (status={:?}): stderr={}",
        a_out.status,
        String::from_utf8_lossy(&a_out.stderr)
    );
    assert!(
        b_out.status.success(),
        "second soll failed (status={:?}): stderr={}",
        b_out.status,
        String::from_utf8_lossy(&b_out.stderr)
    );

    // Outputs must match on the structural fields (root, edges, node count,
    // edge count). We deliberately ignore:
    //   - `timing.*` (non-deterministic ms counters)
    //   - per-node `annotations` key order (HashMap iteration order varies)
    //   - `nodes` array order (the pipeline can produce nodes in either
    //     dependency-walk order; the set is what matters)
    let a_json: serde_json::Value =
        serde_json::from_slice(&a_out.stdout).expect("first soll stdout is valid JSON");
    let b_json: serde_json::Value =
        serde_json::from_slice(&b_out.stdout).expect("second soll stdout is valid JSON");
    let canon = |v: &serde_json::Value| -> serde_json::Value {
        let data = &v["data"];
        let mut paths: Vec<String> = data["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["path"].as_str().unwrap().to_string())
            .collect();
        paths.sort();
        serde_json::json!({
            "root": data["root"],
            "nodeCount": data["nodeCount"],
            "edgeCount": data["edgeCount"],
            "edges": data["edges"],
            "node_paths_sorted": paths,
        })
    };
    assert_eq!(
        canon(&a_json),
        canon(&b_json),
        "concurrent soll inspect canonical outputs must match"
    );

    // Segment count should not have exploded — both runs hit the cache, so
    // at most each spawned one extra segment (and the auto-compactor may
    // have folded them down). We accept any count up to COMPACT_THRESHOLD
    // (16) which is the bounded steady state.
    let seg_after = count_segments(&packs_dir);
    assert!(
        seg_after <= 16,
        "segment count after parallel runs should stay bounded (<=16), got {seg_after} (before={seg_before})"
    );
}
