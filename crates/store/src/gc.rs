//! Garbage collection for the Soll cache.
//!
//! This module provides two complementary GC strategies:
//!
//! - **Age-based pruning** ([`prune_stale_manifests`]): removes manifests (and
//!   their corresponding pack files) that have not been accessed recently.
//! - **Reachability GC** ([`reachability_gc`]): deletes blobs from the blob store
//!   that are not referenced by any surviving manifest.
//!
//! Both strategies are intentionally conservative: they never delete a blob that
//! is reachable from at least one manifest file on disk.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, SystemTime};

use crate::manifest::{list_manifests, read_manifest};
use crate::segment::store::SegmentStore;

/// Diagnostic snapshot of the on-disk cache state.
///
/// Returned by [`collect_cache_info`] so callers can display cache statistics
/// or decide whether to trigger a GC pass.
pub struct CacheInfo {
    /// Number of manifest files found in the manifests directory.
    pub manifest_count: usize,
    /// Total number of blobs currently in the blob store.
    pub blob_count: usize,
    /// Number of pack files found in the packs directory.
    pub pack_count: usize,
    /// Number of blobs in the store that are not referenced by any manifest.
    pub unreferenced_blobs: usize,
}

/// Delete manifests (and their corresponding pack files) older than `max_age`.
///
/// Scans `manifests_dir` for files whose filesystem mtime predates
/// `SystemTime::now() - max_age`. For each stale manifest the function also
/// looks for a pack file with the same stem (e.g. `<40-hex>.pack`) in
/// `packs_dir` and removes it if present.
///
/// Returns the number of manifest files deleted. Pack deletions are not
/// counted separately — they are a side-effect of manifest pruning.
///
/// # Errors
///
/// Returns an error string if the manifests directory cannot be read or if
/// deleting a file fails for a reason other than "file not found".
pub fn prune_stale_manifests(
    manifests_dir: &Path,
    packs_dir: &Path,
    max_age: Duration,
) -> Result<usize, String> {
    let cutoff = SystemTime::now()
        .checked_sub(max_age)
        .unwrap_or(SystemTime::UNIX_EPOCH);

    let entries = std::fs::read_dir(manifests_dir)
        .map_err(|e| format!("read_dir failed for {}: {e}", manifests_dir.display()))?;

    let mut deleted = 0usize;

    for entry in entries {
        let entry = entry
            .map_err(|e| format!("directory entry error in {}: {e}", manifests_dir.display()))?;
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();

        // Only consider files ending in ".manifest".
        if !name.ends_with(".manifest") {
            continue;
        }

        let meta = entry
            .metadata()
            .map_err(|e| format!("metadata error for {}: {e}", name))?;
        let mtime = meta
            .modified()
            .map_err(|e| format!("mtime error for {}: {e}", name))?;

        if mtime >= cutoff {
            // File is recent enough — keep it.
            continue;
        }

        // Remove the manifest file.
        match std::fs::remove_file(entry.path()) {
            Ok(()) => {
                deleted += 1;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Already gone — still count as pruned.
                deleted += 1;
            }
            Err(e) => {
                return Err(format!("delete failed for {}: {e}", entry.path().display()));
            }
        }

        // Also remove the corresponding pack file, if it exists.
        if let Some(stem) = name.strip_suffix(".manifest") {
            let pack_path = packs_dir.join(format!("{stem}.pack"));
            match std::fs::remove_file(&pack_path) {
                Ok(()) | Err(_) => {
                    // Best-effort: ignore errors for pack removal.
                }
            }
        }
    }

    Ok(deleted)
}

/// Remove blobs from the store that are not referenced by any manifest.
///
/// Reads every manifest in `manifests_dir`, builds the union of all referenced
/// content hashes, then calls [`SegmentStore::keys_not_in`] to find orphaned
/// blobs and [`SegmentStore::delete_keys`] to remove them.
///
/// Note: deletions are tombstone-deferred — `delete_keys` appends to a
/// `.tombstones` file under `packs/` and the next compaction materializes
/// the deletes (see SEG-007). This is what closes the GC-vs-flusher race.
///
/// Returns the number of blobs deleted.
///
/// # Errors
///
/// Returns an error string if:
/// - the manifests directory cannot be read
/// - querying or deleting blobs in the store fails
pub fn reachability_gc(blob_store: &SegmentStore, manifests_dir: &Path) -> Result<usize, String> {
    // SEG-013: rescan packs/ so segments written by concurrent writers (CLI
    // builds, napi rebuilds) are visible before we compute reachability.
    // Without this, GC could observe an empty `iter_all_keys()` while another
    // process has just landed a fresh segment, leading to either spurious
    // empty work or — worse — tombstoning reachable keys on the next pass
    // (the manifest scan sees them, the segment scan does not). Debounced by
    // packs/ mtime so single-process callers do almost no extra work.
    if let Err(e) = blob_store.reprepare() {
        tracing::warn!(error = %e, "SegmentStore::reprepare in reachability_gc failed; continuing with current snapshot");
    }

    // Build the reachability set: all hashes referenced by any manifest.
    let commits = list_manifests(manifests_dir)?;
    let mut keep: HashSet<[u8; 8]> = HashSet::new();
    for commit in &commits {
        if let Some(manifest) = read_manifest(manifests_dir, commit) {
            for (_, hash) in manifest.entries {
                keep.insert(hash);
            }
        }
    }

    // Find blobs not reachable from any manifest. SegmentStore::keys_not_in
    // returns Vec<Key> directly (it's an in-memory scan over already-loaded
    // segment indices), so there is no fallible step here.
    let orphans = blob_store.keys_not_in(&keep);
    let count = orphans.len();
    // SegmentStore::delete_keys records tombstones to packs/.tombstones; the
    // next compaction physically removes the bytes (SEG-007 tombstone-defer).
    blob_store
        .delete_keys(&orphans)
        .map_err(|e| format!("delete_keys failed: {e}"))?;

    Ok(count)
}

/// Collect a diagnostic snapshot of the current cache state.
///
/// Counts manifests, blobs, pack files, and unreferenced blobs without
/// performing any deletions. Callers can use this to display cache stats
/// or decide whether a GC pass is warranted.
///
/// # Errors
///
/// Returns an error string if any directory scan or blob store query fails.
pub fn collect_cache_info(
    blob_store: &SegmentStore,
    manifests_dir: &Path,
    packs_dir: &Path,
) -> Result<CacheInfo, String> {
    // Count manifests.
    let manifest_count = list_manifests(manifests_dir)?.len();

    // Count blobs. SegmentStore::count is an in-memory scan; no I/O,
    // no fallible step.
    let blob_count = blob_store.count();

    // Count pack files.
    let pack_count = count_files_with_extension(packs_dir, ".pack")?;

    // Count unreferenced blobs.
    let commits = list_manifests(manifests_dir)?;
    let mut keep: HashSet<[u8; 8]> = HashSet::new();
    for commit in &commits {
        if let Some(manifest) = read_manifest(manifests_dir, commit) {
            for (_, hash) in manifest.entries {
                keep.insert(hash);
            }
        }
    }
    let unreferenced_blobs = blob_store.keys_not_in(&keep).len();

    Ok(CacheInfo {
        manifest_count,
        blob_count,
        pack_count,
        unreferenced_blobs,
    })
}

/// Count files in `dir` whose names end with `extension`.
///
/// Returns `Ok(0)` when the directory does not exist, so callers do not need
/// to create the packs directory before calling [`collect_cache_info`].
///
/// # Errors
///
/// Returns an error string if the directory exists but cannot be read.
fn count_files_with_extension(dir: &Path, extension: &str) -> Result<usize, String> {
    if !dir.exists() {
        return Ok(0);
    }
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("read_dir failed for {}: {e}", dir.display()))?;
    let mut count = 0usize;
    for entry in entries {
        let entry =
            entry.map_err(|e| format!("directory entry error in {}: {e}", dir.display()))?;
        let file_name = entry.file_name();
        if file_name.to_string_lossy().ends_with(extension) {
            count += 1;
        }
    }
    Ok(count)
}
