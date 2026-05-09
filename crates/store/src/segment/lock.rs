//! PID-aware advisory compaction lock using flock.
//!
//! Provides non-blocking lock acquisition with stale-lock recovery via PID liveness
//! probing. Follows the spike design in docs/spikes/blob-store/spike-snapshot/compactor.rs.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

/// Result of attempting to acquire the compaction lock.
#[derive(Debug)]
pub enum LockOutcome {
    /// We hold the lock; drop the guard to release.
    Acquired(LockGuard),
    /// Another live process holds it (carries that process's PID for diagnostics).
    HeldByLive(u32),
}

/// RAII guard for the compaction lock. Closes the file (releasing flock) and
/// unlinks the lockfile on drop. Drop is best-effort — errors are ignored
/// because by the time Drop runs the holder is exiting anyway.
#[derive(Debug)]
pub struct LockGuard {
    #[allow(dead_code)] // Needed to keep flock active; released when file drops
    file: File,
    path: PathBuf,
}

impl Drop for LockGuard {
    /// Best-effort cleanup: unlink lockfile and release flock.
    ///
    /// Errors from `remove_file` are silently ignored because:
    /// 1. The flock is released by closing the fd (when `file` drops), so
    ///    the lock is already released regardless of unlink success.
    /// 2. A failed unlink leaves a stale-but-unlocked file that the next
    ///    acquire will clean up via the PID liveness probe.
    /// 3. By the time Drop runs, the holder process is exiting, so there's
    ///    no meaningful recovery action.
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Non-blocking acquire of the compaction lock via flock + PID liveness probe.
///
/// Writes our PID into `lock_path` on success so subsequent contention can
/// verify holder liveness. Returns `Acquired(LockGuard)` on success.
///
/// On `EWOULDBLOCK` (lock held): reads the holder's PID, probes liveness via
/// `kill(pid, 0)`. If dead (`ESRCH`), unlinks the stale lockfile and retries
/// once. If alive (or PID unparseable), returns `HeldByLive(pid)` so the
/// caller can bail cleanly.
///
/// Retries at most twice (original attempt + one stale-lock recovery). If the
/// second attempt also hits `EWOULDBLOCK`, returns `HeldByLive` defensively
/// to avoid infinite retry loops.
#[cfg(unix)]
pub fn try_acquire(lock_path: &Path) -> io::Result<LockOutcome> {
    // Retry loop: attempt at most twice (original + one retry on stale lock)
    for attempt in 0..2 {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;

        // SAFETY: flock is a POSIX FFI call. We pass a valid file descriptor
        // and LOCK_EX | LOCK_NB flags.
        let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };

        if result == 0 {
            // Acquired! Write our PID.
            file.set_len(0)?;
            file.seek(SeekFrom::Start(0))?;
            let pid = std::process::id();
            write!(file, "{pid}")?;
            file.flush()?;
            return Ok(LockOutcome::Acquired(LockGuard {
                file,
                path: lock_path.to_path_buf(),
            }));
        }

        // Check the error
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::WouldBlock {
            return Err(err);
        }

        // Lock is held by someone else. Read their PID.
        let mut contents = String::new();
        file.read_to_string(&mut contents)?;
        let holder_pid: Option<u32> = contents.trim().parse().ok();

        // If we couldn't parse a PID (corrupted lockfile or non-PID content),
        // treat as live (conservative: don't reclaim a lock we can't verify).
        // Return PID 0 as a sentinel for "unknown holder".
        let holder_pid = match holder_pid {
            Some(p) => p,
            None => return Ok(LockOutcome::HeldByLive(0)),
        };

        // SAFETY: kill is a POSIX FFI call. We probe liveness with signal 0.
        // Special case: if holder_pid == our PID, treat as alive (don't try to
        // kill ourselves).
        let alive = unsafe {
            if holder_pid == std::process::id() {
                true
            } else {
                let r = libc::kill(holder_pid as libc::pid_t, 0);
                if r == 0 {
                    true
                } else {
                    let e = io::Error::last_os_error();
                    // ESRCH = no such process; EPERM = exists but other user.
                    // If raw_os_error is None, treat as alive (conservative).
                    e.raw_os_error() != Some(libc::ESRCH)
                }
            }
        };

        if alive {
            return Ok(LockOutcome::HeldByLive(holder_pid));
        }

        // Stale lock: holder is dead. Unlink and retry once.
        let _ = fs::remove_file(lock_path);

        if attempt == 1 {
            // Defensive: after the second WouldBlock, even if ESRCH, return HeldByLive
            // to avoid infinite retry loops in wedged states.
            return Ok(LockOutcome::HeldByLive(holder_pid));
        }
    }

    // Should never reach here due to the attempt loop, but be defensive.
    Ok(LockOutcome::HeldByLive(0))
}

/// Non-Unix stub: always returns `HeldByLive(0)`.
///
/// Compaction requires Unix flock semantics (non-blocking, process-death
/// cleanup). On non-Unix platforms, callers interpret `HeldByLive` as
/// "compaction unavailable" and skip the compaction attempt.
///
/// In practice, `SegmentStore::open` will fail with `Unsupported` on non-Unix
/// (SEG-014), so this stub is never reached. It exists to allow the module to
/// compile cross-platform during development.
#[cfg(not(unix))]
pub fn try_acquire(_lock_path: &Path) -> io::Result<LockOutcome> {
    Ok(LockOutcome::HeldByLive(0))
}
