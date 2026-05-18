//! AC-5: 200 sequential SegmentStore::flush calls keep the on-disk segment
//! count within `COMPACT_THRESHOLD` (16).
//!
//! Validates the auto-trigger policy locked in by SEG-010 — flush spawns
//! `maybe_compact_async` when segment_count > THRESHOLD, the background
//! compactor coalesces, and the Drop path (via join_compactor) finishes
//! any in-flight pass before the test inspects on-disk state.

use soll_store::segment::store::{SegmentStore, COMPACT_THRESHOLD};
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
use tempfile::TempDir;

fn make_fact(i: usize) -> CachedFileFact {
    let mut key = [0u8; 8];
    key[..8].copy_from_slice(&(i as u64).to_le_bytes());
    CachedFileFact {
        path: format!("src/f{i:04}.ts"),
        content_hash: key,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xAA; 8],
    }
}

fn count_segments(packs: &std::path::Path) -> usize {
    std::fs::read_dir(packs)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|ex| ex == "seg"))
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn ac5_two_hundred_flushes_stay_within_threshold() {
    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    // 200 separate single-key flushes; each emits one segment until the
    // background compactor catches up. The compactor is triggered inside
    // flush() once segment_count crosses COMPACT_THRESHOLD.
    for i in 0..200 {
        BlobCache::put(&*store, &make_fact(i));
        BlobCache::flush(&*store).expect("flush succeeds");
    }

    // Wait for the in-flight compactor to finish before observing disk state.
    // We use the explicit handshake instead of relying on Drop because we
    // want to assert from a still-live Arc<SegmentStore>.
    store.join_compactor();

    let packs = tmp.path().join("packs");
    let final_count = count_segments(&packs);

    assert!(
        final_count <= COMPACT_THRESHOLD,
        "segment count {final_count} must be <= COMPACT_THRESHOLD ({COMPACT_THRESHOLD}) after 200 flushes"
    );

    // Sanity: spot-check that the data is still readable.
    for i in [0usize, 17, 99, 150, 199] {
        let key = make_fact(i).content_hash;
        assert!(
            BlobCache::get(&*store, &key).is_some(),
            "key {i} should be readable after compaction; flush series produced {final_count} final segments"
        );
    }
}
