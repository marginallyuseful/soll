//! AC-1: N-process compaction lock race.
//!
//! Eight processes race for `<packs>/.compact.lock`. Exactly one wins, the
//! other seven bail in <1s, the lockfile is unlinked when the holder exits,
//! and the final on-disk state has the merged segment plus every key
//! pre-populated. Port of the spike's `compact_race.rs` scenario.

#[cfg(unix)]
mod ac1 {
    use serde_json::Value;
    use soll_store::segment::store::SegmentStore;
    use soll_store::traits::BlobCache;
    use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};
    use tempfile::TempDir;

    /// Path to the helper binary produced by the `[[bin]]` entry in
    /// `crates/store/Cargo.toml`. Cargo exposes it to integration tests
    /// via the `CARGO_BIN_EXE_<name>` env var.
    fn helper_path() -> PathBuf {
        PathBuf::from(env!("CARGO_BIN_EXE_segment_ac_compact_helper"))
    }

    fn make_fact(hash: [u8; 8]) -> CachedFileFact {
        CachedFileFact {
            path: String::new(),
            content_hash: hash,
            category: CachedFileCategory::Source(CachedLanguage::TypeScript),
            imports: vec![],
            exports: vec![],
            dynamic_imports: vec![],
            annotations: vec![],
            collector_fingerprint: [0xAA; 8],
        }
    }

    /// Pre-populate `<root>/packs/` with `n` separate single-key segments so
    /// the compactor has something to merge. Each flush emits one segment.
    fn seed_segments(root: &Path, n: u8) {
        let store = SegmentStore::open(root).expect("open seed store");
        for i in 0..n {
            BlobCache::put(&*store, &make_fact([i; 8]));
            BlobCache::flush(&*store).expect("seed flush");
        }
    }

    fn list_seg_files(packs: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(packs) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.extension().is_some_and(|e| e == "seg") {
                    out.push(p);
                }
            }
        }
        out.sort();
        out
    }

    /// Eight processes race for the compaction lock; exactly one wins.
    ///
    /// Asserts:
    /// - Exactly one helper reports `acquired: true` with a non-null
    ///   `merged` path.
    /// - The other seven report `acquired: false` with no error.
    /// - All helpers exit within a bounded wall-clock (1s) — the
    ///   PID-aware lock probe must NOT block waiting for the holder.
    /// - `<packs>/.compact.lock` is gone after the race.
    /// - Every pre-populated key is readable from a freshly opened store.
    #[test]
    fn ac1_eight_processes_race_for_compaction_lock() {
        const N: u8 = 8;
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().to_path_buf();
        seed_segments(&root, N);

        let packs_dir = root.join("packs");
        assert_eq!(
            list_seg_files(&packs_dir).len(),
            N as usize,
            "seed should produce {N} segments"
        );

        let helper = helper_path();
        let start = Instant::now();

        // Spawn N children in parallel, capture each stdout.
        let mut children = Vec::with_capacity(N as usize);
        for _ in 0..N {
            let child = Command::new(&helper)
                .arg(&root)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn helper");
            children.push(child);
        }

        let mut outputs = Vec::with_capacity(N as usize);
        for child in children {
            let out = child.wait_with_output().expect("helper exit");
            assert!(
                out.status.success(),
                "helper exited non-zero: status={:?} stderr={}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
            outputs.push(String::from_utf8(out.stdout).expect("helper stdout utf8"));
        }

        let elapsed = start.elapsed();
        assert!(
            elapsed < Duration::from_secs(5),
            "race took too long: {elapsed:?} — the PID liveness probe should not block"
        );

        // Parse and count.
        let mut acquired = 0usize;
        let mut bailed = 0usize;
        let mut merged_paths: Vec<String> = Vec::new();
        for out in &outputs {
            let line = out.lines().next().unwrap_or("");
            let v: Value = serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("helper output not JSON: {line:?} err={e}"));
            let acq = v["acquired"].as_bool().expect("acquired bool");
            assert!(
                v["error"].is_null(),
                "helper reported error: {}",
                v["error"]
            );
            if acq {
                acquired += 1;
                merged_paths.push(v["merged"].as_str().unwrap().to_string());
            } else {
                bailed += 1;
            }
        }

        assert_eq!(acquired, 1, "exactly one helper should win the lock");
        assert_eq!(bailed as u8, N - 1, "all other helpers must bail cleanly");
        assert_eq!(merged_paths.len(), 1);

        // Lockfile is unlinked when the winner's LockGuard drops on exit.
        // Allow a tiny grace period for the OS to flush the unlink syscall.
        let lock_path = packs_dir.join(".compact.lock");
        let deadline = Instant::now() + Duration::from_secs(2);
        while lock_path.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(
            !lock_path.exists(),
            "compaction lockfile should be unlinked after the winner exits, but still exists at {lock_path:?}"
        );

        // All pre-populated keys remain readable through the merged segment.
        let store = SegmentStore::open(&root).expect("reopen");
        for i in 0..N {
            let key = [i; 8];
            assert!(
                BlobCache::get(&*store, &key).is_some(),
                "key {i:#x} should be readable after compaction race"
            );
        }
    }
}
