//! Compaction with PID-aware advisory locking.
//!
//! Design:
//!   - Compaction holds an exclusive `flock` on `<root>/packs/.compact.lock`.
//!   - The lockfile contains the holder's PID as a decimal ASCII string.
//!   - On lock contention, a new compactor reads the PID and probes
//!     `kill(pid, 0)`; if the holder is dead (ESRCH), the lockfile is
//!     unlinked and the lock is retried.
//!   - The lock is released by closing the fd (Drop). flock semantics on
//!     macOS/Linux release on close.
//!
//! Crash recovery:
//!   - Stale `*.tmp` files (segment writes interrupted mid-flush) are swept
//!     when any process enters `compact_with_lock`.
//!   - Stale `.compact.lock` from a dead PID is unlinked at acquisition.
//!   - A SIGKILL during compaction leaves zero corruption: the new segment
//!     is renamed in only after it is fully written, and old segments are
//!     unlinked only after the new one is in place. Worst case: leftover
//!     `*.tmp` (next compactor sweeps it) or a fully-written new segment
//!     PLUS old segments still present (next compactor merges all of them
//!     and dedupes by content key — safe because content-addressed).

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::segment::{compact_segments_to, list_segments};

/// Result of attempting to acquire the compaction lock.
pub enum LockOutcome {
    /// We hold the lock; drop the guard to release.
    Acquired(LockGuard),
    /// Another live process holds it; we should bail out cleanly.
    HeldByLive(u32),
}

/// RAII guard for the compaction lock. Closes the fd on drop, releasing flock.
pub struct LockGuard {
    file: fs::File,
    path: PathBuf,
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        // Best-effort: remove the lockfile so the next process doesn't have to
        // reclaim a stale-but-clean entry. flock is released by closing the fd
        // anyway, but unlinking + closing is cleaner.
        let _ = fs::remove_file(&self.path);
        // file drops here, releasing flock implicitly.
    }
}

/// Try to acquire the compaction lock. Returns immediately (non-blocking).
///
/// Steps:
///   1. Open/create `<lock_path>` for read+write.
///   2. flock(LOCK_EX | LOCK_NB).
///      - On success: write our PID, return Acquired.
///      - On EWOULDBLOCK: read existing PID, kill(pid, 0). If dead, unlink
///        and retry once. If alive, return HeldByLive.
pub fn try_acquire(lock_path: &Path) -> io::Result<LockOutcome> {
    for attempt in 0..2 {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;

        let result = unsafe {
            libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB)
        };
        if result == 0 {
            // Acquired. Truncate + write our PID.
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            let pid = std::process::id();
            write!(file, "{pid}")?;
            file.flush()?;
            return Ok(LockOutcome::Acquired(LockGuard { file, path: lock_path.to_path_buf() }));
        }

        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::WouldBlock {
            return Err(err);
        }

        // Lock contended. Read the holder's PID.
        let mut s = String::new();
        file.read_to_string(&mut s)?;
        let holder_pid: Option<u32> = s.trim().parse().ok();

        // If we couldn't parse a PID, treat as live (be conservative).
        let holder_pid = match holder_pid {
            Some(p) => p,
            None => return Ok(LockOutcome::HeldByLive(0)),
        };

        // Probe liveness via kill(pid, 0).
        let alive = unsafe {
            // Don't try to signal ourselves and assume we're alive.
            if holder_pid == std::process::id() {
                true
            } else {
                let r = libc::kill(holder_pid as libc::pid_t, 0);
                if r == 0 { true }
                else {
                    let e = io::Error::last_os_error();
                    // ESRCH = no such process; EPERM = exists but other user.
                    e.raw_os_error() != Some(libc::ESRCH)
                }
            }
        };

        if alive {
            return Ok(LockOutcome::HeldByLive(holder_pid));
        }

        // Stale lock: holder is dead. Unlink + retry once.
        let _ = fs::remove_file(lock_path);
        if attempt == 1 {
            return Ok(LockOutcome::HeldByLive(holder_pid));
        }
    }
    Ok(LockOutcome::HeldByLive(0))
}

/// Sweep stale `*.tmp` files left behind by interrupted flush/compact runs.
/// Called at the start of every compaction; safe because any process actively
/// writing a `.tmp` is doing so to a unique filename and will rename it before
/// any reader sees it (so unlinking abandoned `.tmp` is harmless).
pub fn sweep_stale_temps(packs_dir: &Path) -> io::Result<usize> {
    if !packs_dir.exists() { return Ok(0); }
    let mut swept = 0;
    for entry in fs::read_dir(packs_dir)? {
        let entry = entry?;
        let p = entry.path();
        if let Some(ext) = p.extension() {
            if ext == "tmp" {
                if fs::remove_file(&p).is_ok() { swept += 1; }
            }
        }
    }
    Ok(swept)
}

/// Compaction entry point with full lock + recovery semantics.
///
/// Returns:
///   - Ok(Some(new_seg_path)) on successful compaction
///   - Ok(None) if another live process already holds the lock (graceful bail)
///   - Err on I/O failure
pub fn compact_with_lock(
    root: &Path,
    drop_keys: &std::collections::HashSet<[u8; 8]>,
) -> io::Result<Option<PathBuf>> {
    let packs = root.join("packs");
    fs::create_dir_all(&packs)?;
    let lock_path = packs.join(".compact.lock");

    let _guard = match try_acquire(&lock_path)? {
        LockOutcome::Acquired(g) => g,
        LockOutcome::HeldByLive(_pid) => return Ok(None),
    };

    sweep_stale_temps(&packs)?;

    let segments = list_segments(&packs)?;
    if segments.len() < 2 {
        // Nothing meaningful to compact.
        return Ok(None);
    }

    let new_seg = compact_segments_to(&packs, &segments, drop_keys)?;
    Ok(Some(new_seg))
}

/// Auto-compaction trigger. Calls `compact_with_lock` iff segment count
/// exceeds `threshold`. Designed to be called from `flush()` and `open()`.
pub fn maybe_compact(root: &Path, threshold: usize) -> io::Result<bool> {
    let packs = root.join("packs");
    if !packs.exists() { return Ok(false); }
    let count = fs::read_dir(&packs)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "seg").unwrap_or(false))
        .count();
    if count <= threshold { return Ok(false); }
    let drop = std::collections::HashSet::new();
    Ok(compact_with_lock(root, &drop)?.is_some())
}

/// Block waiting for the lock to become free. Used in tests where we want to
/// observe what happens after the previous holder releases.
pub fn wait_for_lock(lock_path: &Path, max: Duration) -> io::Result<bool> {
    let start = std::time::Instant::now();
    while start.elapsed() < max {
        match try_acquire(lock_path)? {
            LockOutcome::Acquired(_g) => return Ok(true), // dropped at end of scope
            LockOutcome::HeldByLive(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    Ok(false)
}
