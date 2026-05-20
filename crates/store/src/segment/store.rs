//! Segment store: manages a collection of immutable segment files.

use parking_lot::{Mutex, RwLock};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::segment::format::Key;
use crate::segment::reader::Segment;

/// Auto-compaction threshold: when `SegmentStore::segment_count() > this`,
/// `SegmentStore::flush` spawns a single background compactor thread
/// (`maybe_compact_async`).
///
/// 16 is the value validated by the spike (`docs/spikes/blob-store/findings.md`):
/// segment count oscillates 1-16 across 200 sequential flushes, keeping warm
/// `get` latency in the always-faster regime relative to the previous redb-
/// backed store.
pub const COMPACT_THRESHOLD: usize = 16;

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
    /// Weak self-reference used by `flush()` to upgrade to an `Arc<SegmentStore>`
    /// and spawn the background compactor with a strong reference. The strong
    /// reference keeps the store alive for the duration of the compaction even
    /// if the original `Arc` is dropped before the thread joins; `Drop` joins
    /// before the destructor returns, so this is belt-and-braces.
    self_weak: Weak<SegmentStore>,
    /// Background compaction handle. Coalesced via `Mutex<Option<...>>`:
    /// at most one inflight compactor per process. `Drop` joins this handle
    /// so processes never exit mid-compaction.
    compactor_handle: Mutex<Option<JoinHandle<()>>>,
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
    #[cfg(unix)]
    pub fn open(root: &Path) -> std::io::Result<Arc<Self>> {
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
        let root_buf = root.to_path_buf();
        let mut set_opt = Some(set);

        // Use Arc::new_cyclic so the store can hold a Weak<Self> and self-trigger
        // background compaction from `flush()` without forcing every method to
        // take `Arc<Self>`. The closure runs once; we move our prepared state in.
        Ok(Arc::new_cyclic(|weak: &Weak<SegmentStore>| {
            let set = set_opt
                .take()
                .expect("new_cyclic closure runs exactly once");
            SegmentStore {
                root: root_buf.clone(),
                set: RwLock::new(set),
                pending: Mutex::new(Vec::new()),
                session_id,
                self_flushed: Mutex::new(false),
                self_weak: weak.clone(),
                compactor_handle: Mutex::new(None),
            }
        }))
    }

    /// Windows/non-Unix stub: returns Unsupported so GitCache::open gracefully
    /// falls through to no-cache mode.
    ///
    /// The segment store relies on mmap and POSIX file semantics (unlink while
    /// open, advisory locking) that are not available or reliable on non-Unix
    /// platforms. Rather than ship a half-working implementation, we return a
    /// clear error so the pipeline runs without a blob cache (matching the
    /// behavior when the cache directory is unavailable).
    #[cfg(not(unix))]
    pub fn open(_root: &Path) -> std::io::Result<Arc<Self>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "soll segment blob store is not supported on this platform; running without a blob cache",
        ))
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

        // Trigger background compaction if we crossed the threshold. Upgrades
        // self_weak to a strong Arc<Self> so the spawned thread can outlive
        // the immediate caller's stack frame.
        if let Some(arc_self) = self.self_weak.upgrade() {
            arc_self.maybe_compact_async();
        }

        Ok(())
    }

    /// Spawn (or coalesce with) a background compaction thread iff
    /// `segment_count() > COMPACT_THRESHOLD`.
    ///
    /// Why this exists: brainstorm-D locked "background compaction post-flush"
    /// as the trigger policy. Synchronous compaction would add 5-50 ms to the
    /// triggering flush and would be visible to napi consumers awaiting the
    /// rebuild result. Background trigger keeps wall-time invisible while still
    /// bounding segment count via the auto-trigger.
    ///
    /// How it coalesces: `compactor_handle: Mutex<Option<JoinHandle<()>>>`
    /// holds at most one inflight handle. Repeated calls observe a live handle
    /// (`is_finished()` returns false) and return immediately - the existing
    /// compactor will absorb the additional segments on its next pass. A
    /// finished handle is cleared so the next call can spawn a fresh thread.
    ///
    /// Errors inside the spawned thread are logged via `tracing::warn` and
    /// never panic the host. The thread captures a `Weak<Self>` and upgrades
    /// per iteration: this lets external owners drop their `Arc` at any time
    /// (the next upgrade fails and the thread exits cleanly), while `Drop`
    /// still joins the handle so processes never exit mid-compaction.
    ///
    /// Called from `flush()` at end of a successful flush. Not called at
    /// `open()` (locked decision D: flush-only triggering keeps the policy
    /// simple and covers both long-lived napi and short-lived CLI).
    pub(crate) fn maybe_compact_async(self: &Arc<Self>) {
        if self.segment_count() <= COMPACT_THRESHOLD {
            return;
        }

        let mut handle_slot = self.compactor_handle.lock();
        // Coalesce: if the previous compactor is still running, do nothing
        // - it will pick up the segment count growth on its next iteration.
        if let Some(h) = handle_slot.as_ref() {
            if !h.is_finished() {
                return;
            }
        }
        // The previous handle (if any) has finished; clear it before spawning.
        *handle_slot = None;

        // The thread holds a Weak<Self> so it does NOT keep the SegmentStore
        // alive. This lets external owners drop their Arc and trigger Drop,
        // which joins us. Each loop iteration upgrades the Weak; if the upgrade
        // fails (last external Arc gone), the thread exits cleanly.
        let weak = Arc::downgrade(self);
        let handle = std::thread::spawn(move || {
            // Loop until segment count is bounded or we hit the iteration cap.
            // Each pass merges everything currently on disk; flushes that land
            // during the pass create new segments which the next iteration
            // absorbs. Bounded at 8 iterations so a pathological hot-loop
            // (e.g. a writer flushing faster than we compact) cannot wedge
            // the thread.
            for _ in 0..8 {
                let store = match weak.upgrade() {
                    Some(s) => s,
                    None => break, // store has been dropped; exit cleanly.
                };
                if store.segment_count() <= COMPACT_THRESHOLD {
                    break;
                }
                match crate::segment::compactor::compact_with_lock(&store) {
                    Ok(Some(path)) => {
                        tracing::debug!(?path, "background compaction pass complete");
                    }
                    Ok(None) => {
                        // Either another process holds the lock, or fewer
                        // than 2 segments exist. Stop iterating.
                        break;
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "background compaction failed");
                        break;
                    }
                }
                // Drop the strong `store` ref before the next iteration so the
                // owning thread can run Drop the moment it releases its Arc.
                drop(store);
            }
        });
        *handle_slot = Some(handle);
    }

    /// Block until any in-flight background compactor finishes.
    ///
    /// Why this exists: the compactor thread holds a strong `Arc<Self>` so it
    /// outlives the store-dropping caller (this is required so a fire-and-forget
    /// call like `flush()` from short-lived contexts still completes the
    /// compaction). Callers that need to observe the post-compaction state on
    /// disk before dropping their `Arc` (tests, GC drivers, the AC-5 acceptance
    /// test in SEG-019) call this method to await completion.
    ///
    /// Idempotent: returns immediately if no compactor is running.
    pub fn join_compactor(&self) {
        let handle = self.compactor_handle.lock().take();
        if let Some(h) = handle {
            if let Err(panic_payload) = h.join() {
                tracing::warn!(
                    ?panic_payload,
                    "background compactor thread panicked during join"
                );
            }
        }
    }

    /// Re-scan `<root>/packs/` for new segments written by other processes.
    ///
    /// Short-circuit: if `self_flushed` is true, this process has emitted the
    /// latest visible state and any reprepare within the same process is a
    /// no-op. (Long-running processes that need to observe peer flushes call
    /// reprepare at well-defined entry points after their own flush is done;
    /// SEG-013 wires those at napi build/rebuild and reachability_gc.)
    ///
    /// Otherwise: always `read_dir(packs/)` and compare disk against the in-
    /// memory segment set. Any `*.seg` on disk that we don't already hold is
    /// loaded via `Segment::open` and merged into the set.
    ///
    /// Why no mtime debounce: the previous implementation short-circuited when
    /// `current_mtime == set.packs_mtime`, but on second-granular filesystems
    /// (ext4 with default mount options on some Linux CI runners) a peer's
    /// rename within the same wall-clock second produces an *unchanged* mtime.
    /// A debounced reprepare would then miss the new segment silently — the
    /// exact failure mode SEG-013 was meant to eliminate. The replacement
    /// (always `read_dir` + set diff) is bounded by `COMPACT_THRESHOLD` (=16)
    /// in steady state, so the cost is a handful of syscalls per reprepare —
    /// negligible against the surrounding pipeline work.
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

        // Snapshot known paths under a SHORT read guard. Drop the guard before
        // doing any I/O so concurrent readers are not blocked on our scan.
        let known_paths: std::collections::HashSet<PathBuf> = {
            let set = self.set.read();
            set.segments.iter().map(|s| s.path.clone()).collect()
        };

        // Do the I/O without holding any lock. Always read_dir — mtime equality
        // is not a reliable "nothing changed" signal on second-granular
        // filesystems (see method docblock).
        let mut new_segments: Vec<Arc<Segment>> = Vec::new();
        if packs_dir.exists() {
            for entry in fs::read_dir(&packs_dir)? {
                let entry = entry?;
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "seg") && !known_paths.contains(&path) {
                    match Segment::open(&path)? {
                        Some(seg) => new_segments.push(Arc::new(seg)),
                        None => continue, // skip-unparseable; tracing::warn already emitted by Segment::open
                    }
                }
            }
        }

        if new_segments.is_empty() {
            // Refresh the cached mtime so post-compaction state stays
            // consistent (replace_segments_after_compact also updates it),
            // but otherwise nothing to do.
            let mut set = self.set.write();
            set.packs_mtime = read_packs_mtime(&packs_dir);
            return Ok(0);
        }

        // Re-acquire the write guard ONLY to mutate the set.
        let mut set = self.set.write();
        let added = new_segments.len();
        set.segments.extend(new_segments);
        set.segments.sort_by(|a, b| a.path.cmp(&b.path));
        set.packs_mtime = read_packs_mtime(&packs_dir);
        Ok(added)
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

    /// Returns the number of unique keys currently cached across all segments.
    ///
    /// Wrapper over `iter_all_keys().len()` exposed for gc.rs::collect_cache_info,
    /// which reports the blob count as part of its diagnostic snapshot. The
    /// underlying read takes a single read lock on the segment set; the lock is
    /// dropped before the count is returned.
    pub fn count(&self) -> usize {
        self.iter_all_keys().len()
    }

    /// Union of keys across all currently-loaded segments. Used by GC (in `gc.rs`,
    /// rewired in SEG-012) to enumerate every cached blob key in a single pass.
    /// Last-write-wins (a key in multiple segments is yielded once).
    ///
    /// Implementation: take a read lock on the segment set, build a HashSet to
    /// deduplicate, drop the lock before allocating the returned Vec — keeps the
    /// critical section tight and never blocks concurrent reads/writes on
    /// allocation.
    pub fn iter_all_keys(&self) -> Vec<Key> {
        use std::collections::HashSet;

        // Take a read lock on the segment set
        let set = self.set.read();

        // Build a HashSet from all segment keys (deduplicates across segments)
        let mut key_set = HashSet::new();
        for segment in &set.segments {
            for key in segment.keys() {
                key_set.insert(*key);
            }
        }

        // Drop the lock before collecting
        drop(set);

        // Return as Vec
        key_set.into_iter().collect()
    }

    /// Keys present in any loaded segment but absent from `keep`. Used by GC
    /// (rewired in SEG-012) to identify unreachable cached keys for deletion.
    /// Streams over segment indices without materializing payloads.
    ///
    /// Implementation: take a read lock, check `keep.contains(k)` per key, collect
    /// the misses into a HashSet to dedupe across segments, drop the lock before
    /// allocating the returned Vec.
    pub fn keys_not_in(&self, keep: &std::collections::HashSet<Key>) -> Vec<Key> {
        use std::collections::HashSet;

        // Take a read lock on the segment set
        let set = self.set.read();

        // Build a HashSet from all segment keys, but only insert if not in keep
        let mut key_set = HashSet::new();
        for segment in &set.segments {
            for key in segment.keys() {
                if !keep.contains(key) {
                    key_set.insert(*key);
                }
            }
        }

        // Drop the lock before collecting
        drop(set);

        // Return as Vec
        key_set.into_iter().collect()
    }

    /// Record `keys` as drop-keys to be honored at the next compaction.
    /// Persisted to `<root>/packs/.tombstones` (line-oriented hex keys, 16 chars
    /// per line + '\n', append-only) so a crash between this call and the next
    /// compaction does not lose the request.
    /// Returns the number of new keys appended (== keys.len() if no I/O error).
    ///
    /// Note: this method may race with compaction (compaction reads tombstones
    /// under .compact.lock, but delete_keys doesn't acquire that lock). Late-arriving
    /// tombstones simply land for the next compaction — this is safe because GC
    /// is best-effort and may be re-run.
    ///
    /// Atomicity: all keys are serialized into a single `Vec<u8>` and written via
    /// one `write_all` syscall. POSIX guarantees write atomicity for sizes ≤
    /// PIPE_BUF (>= 4096 bytes on Linux/macOS), which covers ~256 keys per call —
    /// well above realistic GC batch sizes.
    pub fn delete_keys(&self, keys: &[Key]) -> std::io::Result<usize> {
        use std::fs::OpenOptions;
        use std::io::Write;

        if keys.is_empty() {
            return Ok(0);
        }

        let tombstones_path = self.root.join("packs/.tombstones");

        // Open in append mode (create if missing)
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&tombstones_path)?;

        // Format all keys as hex lines: "{:016x}\n" (17 bytes each)
        let mut buffer = Vec::with_capacity(keys.len() * 17);
        for key in keys {
            let key_u64 = u64::from_le_bytes(*key);
            buffer.extend_from_slice(format!("{:016x}\n", key_u64).as_bytes());
        }

        // Single write_all call for all keys
        file.write_all(&buffer)?;

        Ok(keys.len())
    }

    /// Read-and-clear tombstones for use by the compactor.
    /// Atomic via rename: `<packs>/.tombstones` → `<packs>/.tombstones.processing`,
    /// parse the .processing file, then unlink it on success.
    /// If `.tombstones.processing` already exists at entry (previous compactor crashed
    /// after the rename but before the unlink), parse and unlink it as well.
    /// Returns the union of keys recovered from both files.
    /// Used internally by SEG-009's compactor.
    ///
    /// Note: marked `pub` rather than `pub(crate)` for integration-test visibility
    /// from `crates/store/tests/segment_store_keys_tests.rs`; still intended for
    /// internal compactor use only (SEG-009).
    pub fn take_tombstones(&self) -> std::io::Result<std::collections::HashSet<Key>> {
        use std::collections::HashSet;
        use std::fs;

        let packs_dir = self.root.join("packs");
        let tombstones_path = packs_dir.join(".tombstones");
        let processing_path = packs_dir.join(".tombstones.processing");

        // Rename .tombstones to .tombstones.processing (best-effort; NotFound is fine)
        let _ = fs::rename(&tombstones_path, &processing_path);

        // Parse .tombstones.processing if it exists
        let mut keys = HashSet::new();
        if processing_path.exists() {
            match fs::read_to_string(&processing_path) {
                Ok(content) => {
                    for line in content.lines() {
                        // Parse hex line; skip malformed
                        if let Ok(key_u64) = u64::from_str_radix(line.trim(), 16) {
                            keys.insert(key_u64.to_le_bytes());
                        } else {
                            tracing::warn!(?line, "skipping malformed tombstone line");
                        }
                    }
                }
                Err(e) => {
                    tracing::warn!(?processing_path, ?e, "failed to read tombstones.processing");
                }
            }

            // Unlink the .processing file
            let _ = fs::remove_file(&processing_path);
        }

        Ok(keys)
    }
    /// Replace segments after compaction.
    ///
    /// Called by SEG-009's compactor after successfully merging multiple segments into
    /// one new segment. Updates the loaded segment set to drop the absorbed segments
    /// Atomically replaces the absorbed segments in the loaded set with the new
    /// compacted segment. Used by `compactor::compact_with_lock` (SEG-009) after
    /// a successful merge to keep the in-memory state consistent with the
    /// post-compaction filesystem.
    ///
    /// Why this exists: after compaction unlinks absorbed segments and renames
    /// in the new compact file, readers in this process must observe the new
    /// state without a torn intermediate where neither old nor new is visible.
    /// Existing readers holding `Arc<Segment>` clones from before this call
    /// continue to serve correctly via POSIX mmap-after-unlink semantics; new
    /// readers (those that take a fresh `set.read()` after this method returns)
    /// see exactly the new compact segment.
    ///
    /// How it works: takes a single write guard on the segment set, drops every
    /// `Arc<Segment>` whose path is in `absorbed_paths`, pushes the new segment,
    /// re-sorts by path so newer filenames sort last (preserves last-write-wins
    /// for `get`), and refreshes `packs_mtime` so subsequent `reprepare` calls
    /// debounce against the post-compaction directory state.
    ///
    /// Parameters:
    ///   - `absorbed_paths`: Paths of segments that were merged into the new
    ///     segment. These are removed from the loaded set.
    ///   - `new_segment`: The newly created compacted segment to push.
    ///
    /// Important: this method deliberately does NOT touch `self_flushed`.
    /// Compaction is a logical-state-preserving operation (no new keys, just
    /// reorganization), so peer processes do not need a reprepare to remain
    /// correct after we run.
    pub(crate) fn replace_segments_after_compact(
        &self,
        absorbed_paths: &std::collections::HashSet<std::path::PathBuf>,
        new_segment: std::sync::Arc<Segment>,
    ) -> std::io::Result<()> {
        let packs_dir = self.root.join("packs");

        // Take a write lock to modify the segment set
        let mut set = self.set.write();

        // Remove absorbed segments
        set.segments
            .retain(|seg| !absorbed_paths.contains(&seg.path));

        // Add the new compacted segment
        set.segments.push(new_segment);

        // Re-sort by filename (oldest first)
        set.segments.sort_by(|a, b| a.path.cmp(&b.path));

        // Update packs_mtime
        set.packs_mtime = read_packs_mtime(&packs_dir);

        Ok(())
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

/// Joins the background compactor (if any) so a process owning the store
/// does not exit mid-compaction.
///
/// Why join (not detach): an interrupted compaction can leave a `<seq>-compact.seg.tmp`
/// and a held `.compact.lock` for the next process to clean up. Single compaction
/// is sub-second on realistic workloads (validated by the spike's
/// `microbench_compaction` at ~25 ms for 50k entries), so blocking Drop briefly
/// is the right trade-off.
impl Drop for SegmentStore {
    /// The compactor thread only holds a `Weak<Self>`, so Drop fires as soon
    /// as the last external `Arc<SegmentStore>` is released - even if the
    /// compactor is still running. We must therefore join the handle here so
    /// the OS does not tear down the process (and its mmaps, file handles,
    /// and the `.compact.lock` flock) out from under an in-flight compaction.
    ///
    /// Callers that want to observe post-compaction disk state from the same
    /// thread (without relying on Drop ordering) should call
    /// `join_compactor()` explicitly before inspecting `packs/`.
    fn drop(&mut self) {
        self.join_compactor();
    }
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
