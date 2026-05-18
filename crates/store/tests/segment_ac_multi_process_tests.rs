//! AC-6: multi-process correctness with mixed writers + readers.
//!
//! Four writer processes write a mix of pid-distinct keys and a shared
//! overlap range; four reader processes (opened AFTER the writers exit)
//! must see every expected key via `get_with_retry` within a deadline.
//!
//! This is the deopt-elimination payoff: under the legacy embedded-KV store
//! the second writer would silently deopt to no-cache because of the
//! database write lock. With the segment store, every writer's flush lands its
//! own segment file under `<root>/packs/` and every reader observes them
//! after the SEG-013 reprepare hook (which `get_with_retry` triggers
//! automatically).

#![cfg(unix)]

use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use tempfile::TempDir;

fn helper_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_segment_ac_compact_helper"))
}

#[test]
fn ac6_four_writers_four_readers_all_succeed() {
    const WRITERS: u32 = 4;
    const READERS: u32 = 4;
    const PER_WRITER: u64 = 32;
    const SEEDS: [u32; WRITERS as usize] = [11, 13, 17, 19];

    let tmp = TempDir::new().unwrap();
    let root = tmp.path().to_path_buf();
    // Pre-create packs/ so writers do not race on mkdir.
    std::fs::create_dir_all(root.join("packs")).unwrap();

    let helper = helper_path();
    let seeds_csv = SEEDS
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>()
        .join(",");

    // Spawn all writers concurrently. Each writes per-seed keys + the shared
    // overlap range (content-addressed, so identical bytes per overlap key
    // regardless of which writer landed first).
    let mut writer_children = Vec::with_capacity(WRITERS as usize);
    for &seed in &SEEDS {
        let child = Command::new(&helper)
            .arg("--write")
            .arg(&root)
            .arg(seed.to_string())
            .arg(PER_WRITER.to_string())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn writer");
        writer_children.push(child);
    }

    // Wait for every writer to finish.
    for (i, child) in writer_children.into_iter().enumerate() {
        let out = child.wait_with_output().expect("writer wait");
        assert!(
            out.status.success(),
            "writer #{i} exited non-zero: {:?}; stderr={}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        let line = String::from_utf8_lossy(&out.stdout);
        let v: Value =
            serde_json::from_str(line.lines().next().unwrap_or("")).expect("writer JSON");
        assert_eq!(v["role"], "writer");
    }

    // Spawn readers. Each independently opens the store (so each starts
    // with a fresh in-memory segment list), and uses `get_with_retry` so
    // any stale view is repaired via the reprepare hook.
    let mut reader_children = Vec::with_capacity(READERS as usize);
    for _ in 0..READERS {
        let child = Command::new(&helper)
            .arg("--read")
            .arg(&root)
            .arg(PER_WRITER.to_string())
            .arg("5000") // 5s deadline
            .arg(&seeds_csv)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn reader");
        reader_children.push(child);
    }

    for (i, child) in reader_children.into_iter().enumerate() {
        let out = child.wait_with_output().expect("reader wait");
        assert!(
            out.status.success(),
            "reader #{i} exited non-zero: {:?}; stderr={}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        let line = String::from_utf8_lossy(&out.stdout);
        let v: Value =
            serde_json::from_str(line.lines().next().unwrap_or("")).expect("reader JSON");
        assert_eq!(v["role"], "reader");

        let missing = v["missing"].as_array().expect("missing array");
        let mismatched = v["mismatched"].as_array().expect("mismatched array");

        assert!(
            missing.is_empty(),
            "reader #{i} missing {} keys: first 8 = {:?}",
            missing.len(),
            missing.iter().take(8).collect::<Vec<_>>()
        );
        assert!(
            mismatched.is_empty(),
            "reader #{i} mismatched {} keys: first 8 = {:?}",
            mismatched.len(),
            mismatched.iter().take(8).collect::<Vec<_>>()
        );
    }
}
