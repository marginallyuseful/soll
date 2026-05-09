//! Segment store: manages a collection of immutable segment files.

use parking_lot::{Mutex, RwLock};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::segment::format::Key;
use crate::segment::reader::Segment;

/// Snapshot of all segments visible to this process plus the cached packs/ mtime
/// used to debounce reprepare() calls (brainstorm-E).
pub(crate) struct SegmentSet {
    /// Loaded segments, sorted by filename ascending (oldest first); newer
    /// filenames win on key conflict because they're inserted later.
    pub(crate) segments: Vec<Arc<Segment>>,
    /// mtime of packs/ at the time we last scanned. Used to short-circuit
    /// reprepare() when the directory hasn't changed.
    pub(crate) packs_mtime: Option<SystemTime>,
}

/// Segment-based blob store.
///
/// Manages a collection of immutable segment files under `<root>/packs/`.
/// Provides put/get/flush operations with automatic background compaction.
pub struct SegmentStore {
    root: PathBuf,
    set: RwLock<SegmentSet>,
    pending: Mutex<Vec<(Key, Vec<u8>)>>,
    /// Process-unique session id used in segment filenames.
    session_id: u64,
    /// Set true when this process emits a new segment so reprepare() short-circuits
    /// without trusting filesystem mtime granularity (brainstorm E). Defaults false.
    self_flushed: Mutex<bool>,
}

impl SegmentStore {
    /// Open or create a SegmentStore rooted at `root`.
    ///
    /// Creates `<root>/packs/` lazily, scans for `*.seg` files, parses each via
    /// `Segment::open` (skip-unparseable per SEG-002), and stores the list sorted
    /// by filename ascending. Records `packs/` mtime in the SegmentSet so the
    /// first reprepare() can short-circuit when nothing has changed.
    ///
    /// On Unix this is the canonical entry point; on non-Unix targets a sibling
    /// stub (added in SEG-014) returns ErrorKind::Unsupported so GitCache::open
    /// falls through to no-cache.
    pub fn open(root: &Path) -> std::io::Result<Self> {
        let packs_dir = root.join("packs");
        fs::create_dir_all(&packs_dir)?;

        // Read packs/ mtime before scanning
        let packs_mtime = read_packs_mtime(&packs_dir);

        // Scan for *.seg files
        let mut segment_paths = Vec::new();
        if let Ok(entries) = fs::read_dir(&packs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(ext) = path.extension() {
                    if ext == "seg" {
                        segment_paths.push(path);
                    }
                }
            }
        }

        // Sort by filename ascending (oldest first)
        segment_paths.sort();

        // Load segments (skip unparseable)
        let mut segments = Vec::new();
        for path in segment_paths {
            match Segment::open(&path) {
                Ok(Some(seg)) => segments.push(Arc::new(seg)),
                Ok(None) => {} // skip unparseable
                Err(e) => {
                    // Log error but continue
                    tracing::warn!(?path, ?e, "failed to open segment");
                }
            }
        }

        let set = SegmentSet {
            segments,
            packs_mtime,
        };

        let session_id = generate_session_id();

        Ok(Self {
            root: root.to_path_buf(),
            set: RwLock::new(set),
            pending: Mutex::new(Vec::new()),
            session_id,
            self_flushed: Mutex::new(false),
        })
    }

    /// Returns the root path of this store.
    ///
    /// Used by callers (gc.rs, compactor) to derive sub-paths like
    /// `<root>/packs/.compact.lock`.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Returns the number of currently loaded segments.
    ///
    /// Consumed by SEG-010's auto-compaction threshold check and by GC for
    /// cache-size monitoring.
    pub fn segment_count(&self) -> usize {
        let set = self.set.read();
        set.segments.len()
    }

    /// Returns the session ID for this store instance.
    ///
    /// Used by SEG-005 for generating unique segment filenames.
    pub fn session_id(&self) -> u64 {
        self.session_id
    }

    /// Buffer (key, payload) for write. Holds the bytes in memory until flush().
    ///
    /// Multiple puts of the same key are kept in insertion order; the LAST one
    /// wins on a subsequent get() because get() iterates the pending buffer in
    /// reverse.
    pub fn put(&self, key: Key, payload: Vec<u8>) {
        let mut pending = self.pending.lock();
        pending.push((key, payload));
    }

    /// Look up a payload by key.
    ///
    /// Read order:
    ///   1. Pending buffer (most recent writes from this process), iterated in reverse for last-write-wins.
    ///   2. Loaded segments, iterated in reverse (newest filename first) for last-write-wins across flushes.
    ///
    /// Returns a heap-allocated Vec because callers (BlobCache::get) need owned bytes;
    /// the underlying Segment::get returns a borrowed slice that we copy here.
    pub fn get(&self, key: &Key) -> Option<Vec<u8>> {
        // Check pending buffer in reverse (last-write-wins)
        {
            let pending = self.pending.lock();
            for (k, payload) in pending.iter().rev() {
                if k == key {
                    return Some(payload.clone());
                }
            }
        }

        // Check loaded segments in reverse (newest first)
        let set = self.set.read();
        for segment in set.segments.iter().rev() {
            if let Some(bytes) = segment.get(key) {
                return Some(bytes.to_vec());
            }
        }

        None
    }

    /// Drain the pending buffer into one immutable segment file.
    ///
    /// No-op when pending is empty. Otherwise:
    ///   1. Take the pending Vec (replacing it with empty).
    ///   2. Generate a new filename via writer::segment_filename(<root>/packs, session_id).
    ///   3. Call writer::write_segment.
    ///   4. Open the new segment via Segment::open and push it onto the loaded set under the RwLock write guard.
    ///   5. Set self_flushed = true so subsequent reprepare() short-circuits.
    pub fn flush(&self) -> std::io::Result<()> {
        use crate::segment::writer::{segment_filename, write_segment};

        // Take pending entries
        let entries = {
            let mut pending = self.pending.lock();
            std::mem::take(&mut *pending)
        };

        // No-op when pending is empty
        if entries.is_empty() {
            return Ok(());
        }

        // Generate new segment filename
        let packs_dir = self.root.join("packs");
        let seg_path = segment_filename(&packs_dir, self.session_id);

        // Write segment to disk
        write_segment(&seg_path, &entries)?;

        // Load the new segment
        let new_segment = Segment::open(&seg_path)?.ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "just-written segment failed to parse",
            )
        })?;

        // Push onto loaded set under write lock
        {
            let mut set = self.set.write();
            set.segments.push(Arc::new(new_segment));
        }

        // Set self_flushed flag
        {
            let mut flag = self.self_flushed.lock();
            *flag = true;
        }

        Ok(())
    }

    /// Re-scan `<root>/packs/` for new segments written by other processes.
    ///
    /// Debounce (returns Ok(0) without doing work):
    ///   1. If `self_flushed` is true — this process has emitted the latest
    ///      visible state, so reprepare is a no-op until the next process restart.
    ///      (Long-running processes that need to observe peer flushes should call
    ///      reprepare at well-defined entry points; SEG-013 wires those.)
    ///   2. If `packs/` mtime equals the cached `packs_mtime` in SegmentSet —
    ///      the directory hasn't changed since the last open or reprepare.
    ///
    /// Otherwise: read_dir packs/, Segment::open each `*.seg` not already in the
    /// loaded set, append, sort by filename ascending, update cached mtime.
    ///
    /// Returns the number of newly loaded segments.
    pub fn reprepare(&self) -> std::io::Result<usize> {
        // Check self_flushed flag first
        {
            let flag = self.self_flushed.lock();
            if *flag {
                return Ok(0);
            }
        }

        let packs_dir = self.root.join("packs");

        // Read current mtime
        let current_mtime = read_packs_mtime(&packs_dir);

        // Check if mtime has changed (acquire read lock to peek)
        {
            let set = self.set.read();
            if set.packs_mtime == current_mtime {
                // mtime unchanged, no work needed
                return Ok(0);
            }
        }

        // mtime changed or was None — acquire write lock and scan
        let mut set = self.set.write();

        // Build a set of known paths to avoid double-loading
        let known_paths: std::collections::HashSet<PathBuf> =
            set.segments.iter().map(|s| s.path.clone()).collect();

        // Scan packs/ for new .seg files
        let mut new_segments = Vec::new();
        if let Ok(entries) = fs::read_dir(&packs_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(ext) = path.extension() {
                    if ext == "seg" && !known_paths.contains(&path) {
                        match Segment::open(&path) {
                            Ok(Some(seg)) => new_segments.push(Arc::new(seg)),
                            Ok(None) => {
                                // Skip unparseable (logged in Segment::open)
                            }
                            Err(e) => {
                                tracing::warn!(
                                    ?path,
                                    ?e,
                                    "failed to open segment during reprepare"
                                );
                            }
                        }
                    }
                }
            }
        }

        let new_count = new_segments.len();

        // Append new segments and sort by path (filename ascending)
        if new_count > 0 {
            set.segments.extend(new_segments);
            set.segments.sort_by(|a, b| a.path.cmp(&b.path));
        }

        // Update cached mtime
        set.packs_mtime = current_mtime;

        Ok(new_count)
    }

    /// `get` → on miss, `reprepare` → `get` again.
    ///
    /// For background/multi-process callers; the second `get` only differs from the
    /// first when `reprepare` actually loaded new segments (which the debounce
    /// short-circuits in the common case).
    pub fn get_with_retry(&self, key: &Key) -> std::io::Result<Option<Vec<u8>>> {
        // Try get first
        if let Some(payload) = self.get(key) {
            return Ok(Some(payload));
        }

        // Miss — reprepare and try again
        self.reprepare()?;
        Ok(self.get(key))
    }
}

/// Returns the modification time of the packs directory, used to debounce
/// `reprepare()` scans (brainstorm-E). Returns `None` on metadata read failure
/// (missing directory or permissions); both cases are safe to treat as
/// "unknown — must scan" since the next reprepare will pick up the truth.
fn read_packs_mtime(packs_dir: &Path) -> Option<SystemTime> {
    fs::metadata(packs_dir).and_then(|m| m.modified()).ok()
}

/// Generate a unique session ID for this process.
///
/// Combines process ID with nanoseconds since UNIX epoch to ensure uniqueness
/// across processes and time.
fn generate_session_id() -> u64 {
    let pid = std::process::id() as u64;
    // Safe: SystemTime is expected to be after UNIX_EPOCH on any sane system; default to 0 on clock skew. Uniqueness is preserved because we XOR with PID.
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    (nanos << 16) ^ pid
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn session_id_is_nonzero() {
        let tmp1 = TempDir::new().unwrap();
        let tmp2 = TempDir::new().unwrap();

        let store1 = SegmentStore::open(tmp1.path()).unwrap();
        let store2 = SegmentStore::open(tmp2.path()).unwrap();

        assert_ne!(store1.session_id(), 0);
        assert_ne!(store2.session_id(), 0);
        // Two stores opened in sequence should have different session IDs
        // (different nanos timestamp)
        assert_ne!(store1.session_id(), store2.session_id());
    }

    #[test]
    fn packs_mtime_is_recorded() {
        let tmp = TempDir::new().unwrap();
        let store = SegmentStore::open(tmp.path()).unwrap();

        let set = store.set.read();
        // packs/ was just created, so mtime should be Some
        assert!(set.packs_mtime.is_some());
    }

    #[test]
    fn flush_sets_self_flushed_flag() {
        let tmp = TempDir::new().unwrap();
        let store = SegmentStore::open(tmp.path()).unwrap();

        // Initially self_flushed should be false
        {
            let flag = store.self_flushed.lock();
            assert!(!*flag, "self_flushed should start false");
        }

        // Flush with non-empty pending
        store.put([99u8; 8], b"data".to_vec());
        store.flush().unwrap();

        // Now self_flushed should be true
        {
            let flag = store.self_flushed.lock();
            assert!(*flag, "self_flushed should be true after flush");
        }
    }
}
