//! Segment compaction with PID-aware advisory locking.

use std::fs;
use std::io;
use std::path::Path;

/// Sweep `<packs_dir>/*.tmp` left behind by interrupted writers/compactors.
///
/// Why this is safe: every live writer renames its `.tmp` to its final name
/// before any reader can observe it (writer::write_segment uses temp-then-rename
/// atomically). A `.tmp` file persisting on disk therefore implies the writer
/// crashed mid-write, leaving unobservable garbage. The newer compactor (this
/// process) holds the advisory `.compact.lock`, so no other compactor or writer
/// is racing us on these specific paths.
///
/// Error handling: each unlink is best-effort. Per-file failures are silently
/// skipped (the count returned reflects only successful deletes). Failures are
/// benign because content-addressing re-merges any duplicate keys on the next
/// compaction, and a leftover `.tmp` will simply be retried on the next sweep.
pub fn sweep_stale_temps(packs_dir: &Path) -> io::Result<usize> {
    if !packs_dir.exists() {
        return Ok(0);
    }

    let mut swept = 0;
    for entry in fs::read_dir(packs_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "tmp") && fs::remove_file(&path).is_ok() {
            swept += 1;
        }
    }

    Ok(swept)
}

use crate::segment::format::Key;
use crate::segment::lock::{try_acquire, LockOutcome};
use crate::segment::reader::Segment;
use crate::segment::store::SegmentStore;
use crate::segment::writer::write_segment;
use rustc_hash::FxHashMap;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// Compaction entry point.
///
/// Steps (under the advisory lock):
///   1. try_acquire `<packs>/.compact.lock`. If HeldByLive — bail with Ok(None).
///   2. sweep_stale_temps.
///   3. take_tombstones from the SegmentStore (drop_keys for the merge).
///   4. List segments oldest-first. If <2 — bail with Ok(None).
///   5. Build the merged map (FxHashMap<Key, Vec<u8>>) by walking segments
///      oldest-first; later writes overwrite earlier; skip drop_keys.
///   6. write_segment to `<packs>/<seq:032x>-compact.seg` (uses a `seq` derived
///      from nanos and a special "compact" marker so the filename sorts AFTER
///      every flush segment of the same nanos).
///   7. Unlink each absorbed segment (best-effort: errors are logged via
///      tracing::warn but don't abort — leftovers are merged again on the next
///      compaction by content-addressing).
///   8. Mutate the SegmentStore's loaded set to drop the absorbed Arc<Segment>s
///      and push the new compacted Arc<Segment>.
///
/// Returns:
///   - Ok(Some(new_seg_path)) on successful compaction.
///   - Ok(None) when another live process holds the lock OR fewer than 2
///     segments exist (nothing meaningful to compact).
///   - Err on I/O failure during steps 2/4/5/6.
pub fn compact_with_lock(store: &SegmentStore) -> io::Result<Option<PathBuf>> {
    let packs_dir = store.root().join("packs");
    fs::create_dir_all(&packs_dir)?;

    let lock_path = packs_dir.join(".compact.lock");

    // Step 1: Acquire lock
    let _guard = match try_acquire(&lock_path)? {
        LockOutcome::Acquired(g) => g,
        LockOutcome::HeldByLive(_) => return Ok(None),
    };

    // Step 2: Sweep stale temps
    sweep_stale_temps(&packs_dir)?;

    // Step 3: Take tombstones
    let drop_keys = store.take_tombstones()?;

    // Step 4: List segments oldest-first
    let mut segment_paths: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(&packs_dir)? {
        let entry = entry?;
        let path = entry.path();
        if let Some(ext) = path.extension() {
            if ext == "seg" {
                segment_paths.push(path);
            }
        }
    }
    segment_paths.sort();

    if segment_paths.len() < 2 {
        return Ok(None);
    }

    // Step 5: Build merged map
    let mut merged: FxHashMap<Key, Vec<u8>> = FxHashMap::default();
    for path in &segment_paths {
        if let Some(seg) = Segment::open(path)? {
            for key in seg.keys() {
                if drop_keys.contains(key) {
                    continue;
                }
                if let Some(bytes) = seg.get(key) {
                    merged.insert(*key, bytes.to_vec());
                }
            }
        }
    }

    // Step 6: Write the compacted segment
    let seq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let final_path = packs_dir.join(format!("{seq:032x}-compact.seg"));

    // Convert merged map to entries vector
    let mut entries: Vec<(Key, Vec<u8>)> = merged.into_iter().collect();
    // Sort for deterministic output
    entries.sort_by_key(|(k, _)| *k);

    write_segment(&final_path, &entries)?;

    // Step 7: Unlink absorbed segments
    for path in &segment_paths {
        if let Err(e) = fs::remove_file(path) {
            tracing::warn!(?path, ?e, "failed to unlink absorbed segment");
        }
    }

    // Step 8: Replace segments in the loaded set
    let kept_paths: HashSet<PathBuf> = segment_paths.iter().cloned().collect();
    let new_segment = Segment::open(&final_path)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "just-written compact segment failed to parse",
        )
    })?;
    store.replace_segments_after_compact(&kept_paths, Arc::new(new_segment))?;

    Ok(Some(final_path))
}
