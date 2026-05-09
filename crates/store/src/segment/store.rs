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
    #[allow(dead_code)] // Used in SEG-006
    pub(crate) packs_mtime: Option<SystemTime>,
}

/// Segment-based blob store.
///
/// Manages a collection of immutable segment files under `<root>/packs/`.
/// Provides put/get/flush operations with automatic background compaction.
pub struct SegmentStore {
    root: PathBuf,
    set: RwLock<SegmentSet>,
    #[allow(dead_code)] // Used in SEG-005
    pending: Mutex<Vec<(Key, Vec<u8>)>>,
    /// Process-unique session id used in segment filenames.
    session_id: u64,
    /// Set true when this process emits a new segment so reprepare() short-circuits
    /// without trusting filesystem mtime granularity (brainstorm E). Defaults false.
    #[allow(dead_code)] // Used in SEG-005, SEG-006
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
}
