//! AC-2 + AC-4 acceptance tests.
//!
//! AC-2: SIGKILL the holder of `<packs>/.compact.lock`. The next process
//! reclaims the lock via the PID liveness probe (the holder's PID no longer
//! resolves to a running process, so `kill(pid, 0)` returns ESRCH; the lock
//! file is unlinked + retried) and completes compaction with no key loss.
//!
//! AC-4: SIGKILL mid-compaction leaves a `<seq>-compact.seg.tmp` plus a
//! stale `.compact.lock` behind. The next compactor sweeps `.tmp` via
//! `sweep_stale_temps` and reclaims the lock via the same liveness probe.
//!
//! We fabricate the post-crash state directly for AC-4 — actually crashing
//! a process mid-compaction is racy and gives no extra coverage over a
//! fabrication that exercises the same code paths.

#![cfg(unix)]

use soll_store::segment::compactor::{compact_with_lock, sweep_stale_temps};
use soll_store::segment::store::SegmentStore;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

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

/// Pre-populate `<root>/packs/` with `n` separate single-key segments.
fn seed_segments(root: &Path, n: u8) {
    let store = SegmentStore::open(root).expect("open seed store");
    for i in 0..n {
        BlobCache::put(&*store, &make_fact([i; 8]));
        BlobCache::flush(&*store).expect("seed flush");
    }
}

/// AC-2: SIGKILL the lock holder; the next compactor reclaims and finishes.
///
/// 1. Pre-populate 4 segments.
/// 2. Spawn a helper in `--hold-lock` mode; wait until it prints
///    `LOCKED <pid>` so we know the flock is held.
/// 3. SIGKILL the helper. The flock dies with the process but the lockfile
///    persists on disk (writes the holder's PID for liveness probing).
/// 4. From the test process, call `compact_with_lock`. The PID liveness
///    probe must find the PID dead, unlink the stale lockfile, retry, and
///    successfully merge — yielding `Ok(Some(merged_path))`.
/// 5. All pre-populated keys remain readable from a fresh store handle.
#[test]
fn ac2_next_process_reclaims_lock_after_holder_sigkill() {
    const N: u8 = 4;
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().to_path_buf();
    seed_segments(&root, N);

    let packs = root.join("packs");
    let lock_path = packs.join(".compact.lock");

    // Spawn helper that grabs the lock and sleeps.
    let mut child = Command::new(helper_path())
        .arg("--hold-lock")
        .arg(&root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn hold-lock helper");

    // Wait for the helper to confirm it holds the lock.
    let stdout = child.stdout.take().expect("helper stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let mut got_pid: Option<u32> = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) > 0 {
            if let Some(pid_str) = line.strip_prefix("LOCKED ") {
                got_pid = Some(pid_str.trim().parse::<u32>().expect("LOCKED pid parses"));
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let helper_pid = match got_pid {
        Some(p) => p,
        None => {
            let _ = child.kill();
            panic!("helper did not announce lock within timeout; got: {line:?}");
        }
    };
    assert!(
        lock_path.exists(),
        "lockfile must exist while helper holds it"
    );

    // SIGKILL the helper. Use std's kill() which sends SIGKILL on Unix.
    child.kill().expect("kill helper");
    let status = child.wait().expect("wait helper");
    assert!(
        !status.success(),
        "helper should have been killed, not exited cleanly: {status:?}"
    );

    // Lockfile still on disk (the dead holder didn't get to unlink it).
    assert!(
        lock_path.exists(),
        "lockfile should persist on disk after SIGKILL (the PID liveness probe must clean it up)"
    );

    // Verify the helper PID is in fact dead (sanity — kill(pid,0) returns ESRCH).
    // SAFETY: kill(pid, 0) is a side-effect-free signal that probes liveness.
    let alive = unsafe { libc::kill(helper_pid as libc::pid_t, 0) } == 0;
    assert!(
        !alive,
        "helper PID {helper_pid} should be dead after SIGKILL"
    );

    // Drive compaction from the test process. PID liveness probe must unlink
    // the stale lockfile and let us acquire on retry.
    let store = SegmentStore::open(&root).expect("open store after holder kill");
    let merged = compact_with_lock(&store)
        .expect("compact_with_lock must succeed after stale-lock recovery")
        .expect("with >=2 segments compaction must produce a merged segment");
    assert!(merged.exists(), "merged segment file must exist on disk");
    assert!(
        !lock_path.exists(),
        "the lockfile must be unlinked after the winning LockGuard drops"
    );

    // All keys readable from a freshly opened store.
    let store2 = SegmentStore::open(&root).expect("reopen");
    for i in 0..N {
        let key = [i; 8];
        assert!(
            BlobCache::get(&*store2, &key).is_some(),
            "key {i:#x} should be readable after stale-lock compaction"
        );
    }
}

/// AC-4: Fabricated post-crash state — a stale `.compact.lock` (with a dead
/// PID) and a leftover `<seq>-compact.seg.tmp` from an interrupted compaction.
///
/// The next compactor must:
/// 1. Sweep the `.tmp` via `sweep_stale_temps` (called inside
///    `compact_with_lock`).
/// 2. Reclaim the lock via the PID liveness probe (the dead PID resolves
///    to ESRCH).
/// 3. Produce a merged segment.
/// 4. Leave no `.tmp` behind and no `.compact.lock` behind.
#[test]
fn ac4_next_compactor_sweeps_tmp_after_mid_compaction_sigkill() {
    const N: u8 = 4;
    let tmp = TempDir::new().unwrap();
    let root = tmp.path().to_path_buf();
    seed_segments(&root, N);

    let packs = root.join("packs");
    let lock_path = packs.join(".compact.lock");
    let stale_tmp = packs.join("deadbeef-compact.seg.tmp");

    // Fabricate the leftover .tmp file (simulating a writer that crashed
    // before its temp+rename).
    std::fs::write(&stale_tmp, b"partial compaction garbage").expect("write stale tmp");
    assert!(stale_tmp.exists());

    // Fabricate a stale lockfile with a dead PID. We use PID 1 here only if
    // we can confirm it is NOT alive on this system; otherwise we pick the
    // largest non-running PID we can find. Most systems have an unused PID
    // somewhere in the high range — we walk upward from u32::MAX-1 and
    // verify with kill(pid, 0).
    let dead_pid = find_dead_pid().expect("could not synthesize a dead PID for stale lock test");
    std::fs::write(&lock_path, dead_pid.to_string()).expect("write stale lockfile");

    // Drive compaction.
    let store = SegmentStore::open(&root).expect("open after fabricated stale state");
    let merged = compact_with_lock(&store)
        .expect("compact must succeed after sweeping stale state")
        .expect("with >=2 segments compaction must produce a merged segment");
    assert!(merged.exists());

    // Stale .tmp swept.
    assert!(
        !stale_tmp.exists(),
        "sweep_stale_temps should have removed the leftover .tmp"
    );
    // Stale lockfile reclaimed and ultimately unlinked.
    assert!(
        !lock_path.exists(),
        "stale .compact.lock should have been unlinked after the LockGuard drops"
    );

    // All seeded keys still readable.
    let store2 = SegmentStore::open(&root).expect("reopen");
    for i in 0..N {
        assert!(
            BlobCache::get(&*store2, &[i; 8]).is_some(),
            "key {i:#x} should be readable after fabricated stale-state compaction"
        );
    }
}

/// Smoke test for `sweep_stale_temps` standalone: dropping a `.tmp` and a
/// non-tmp file shows the function deletes only the `.tmp`.
#[test]
fn sweep_stale_temps_removes_only_tmp_files() {
    let tmp = TempDir::new().unwrap();
    let packs = tmp.path().join("packs");
    std::fs::create_dir_all(&packs).unwrap();
    let stale = packs.join("abc-compact.seg.tmp");
    let real = packs.join("abc.seg");
    std::fs::write(&stale, b"x").unwrap();
    std::fs::write(&real, b"y").unwrap();

    let swept = sweep_stale_temps(&packs).expect("sweep must succeed");
    assert_eq!(swept, 1, "exactly one .tmp file should be swept");
    assert!(!stale.exists());
    assert!(real.exists());
}

/// Walk PIDs downward from the configured ceiling and return the first one
/// that `kill(pid, 0)` reports as ESRCH (not running).
///
/// Why this exists: AC-4 needs a stable "dead PID" to bake into the
/// fabricated stale lockfile. Hard-coding PID 1 (init) does not work because
/// init is always alive. We probe live status with the same syscall the
/// lock module uses, so this test is consistent with production behavior.
fn find_dead_pid() -> Option<u32> {
    // Linux pid_max is usually 32768 or 4194304; macOS is 99998. Walk
    // downward from a high value to find one that is not allocated. We
    // bound the scan at 10_000 iterations so a pathological system does
    // not hang the test.
    let mut pid: i32 = 99_990;
    for _ in 0..10_000 {
        // SAFETY: kill(pid, 0) is side-effect-free — it just checks signal
        // permissions / liveness without delivering a signal.
        let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
        if rc != 0 {
            // errno set to ESRCH (no such process) → safe to use as dead PID.
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::ESRCH) && pid > 1 {
                return Some(pid as u32);
            }
        }
        pid -= 1;
        if pid <= 1 {
            break;
        }
    }
    None
}
