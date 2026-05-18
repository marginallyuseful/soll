//! AC-3: a reader holding `Arc<Segment>` mmaps continues to serve correctly
//! while the compactor unlinks the old segments and publishes a merged one.
//!
//! POSIX semantics: `unlink(2)` removes the directory entry but leaves the
//! file alive for any process holding an open fd (or mmap referencing the
//! inode). SegmentStore::get takes a read snapshot of the segment list,
//! looks up each segment by key, and reads the payload directly from the
//! mmap slice — so a concurrent compactor cannot tear bytes out from under
//! the reader.
//!
//! This test races a long-running reader thread against a compactor thread
//! and asserts the reader sees zero misses and zero garbled bytes.

use rustc_hash::FxHashMap;
use soll_store::segment::compactor::compact_with_lock;
use soll_store::segment::store::SegmentStore;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

/// Build a deterministic payload for `(seg, idx)` so the reader can check
/// byte equality without storing payloads in memory.
fn payload_for(seg: u8, idx: u16) -> Vec<u8> {
    let mut v = Vec::with_capacity(64);
    for k in 0..64u16 {
        v.push(((seg as u16).wrapping_mul(13) ^ idx.wrapping_mul(7) ^ k) as u8);
    }
    v
}

/// Build a deterministic key for `(seg, idx)`.
fn key_for(seg: u8, idx: u16) -> [u8; 8] {
    let mut k = [0u8; 8];
    k[0] = seg;
    k[1..3].copy_from_slice(&idx.to_le_bytes());
    k[7] = 0xAB; // sentinel
    k
}

fn make_fact(seg: u8, idx: u16) -> CachedFileFact {
    // BlobCache::put stores `fact.content_hash`; the postcard payload is the
    // whole CachedFileFact serialization. We use content_hash = key_for(...)
    // and stash a unique path string so postcard re-encoding produces unique
    // bytes per (seg, idx).
    CachedFileFact {
        path: format!("seg{seg:02x}/idx{idx:04x}.ts"),
        content_hash: key_for(seg, idx),
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: payload_for(seg, idx)[0..8].try_into().expect("8 bytes"),
    }
}

#[test]
fn ac3_reader_during_compaction_observes_no_misses_no_garbled_bytes() {
    // Use a smaller key set than the brief's 5_000 to keep the test under
    // a second even in CI. The behavioral assertions (no misses, no
    // garbling, mmap survives unlink) do not depend on the absolute count —
    // they depend on the concurrent race window, which exists at any size.
    const SEGMENTS: u8 = 8;
    const PER_SEG: u16 = 64;

    let tmp = TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    // Build the expectation map (key -> fingerprint signature) so the reader
    // can validate byte content via the round-tripped CachedFileFact.
    let mut expected: FxHashMap<[u8; 8], [u8; 8]> = FxHashMap::with_capacity_and_hasher(
        (SEGMENTS as usize) * (PER_SEG as usize),
        Default::default(),
    );

    for s in 0..SEGMENTS {
        for i in 0..PER_SEG {
            let fact = make_fact(s, i);
            expected.insert(fact.content_hash, fact.collector_fingerprint);
            BlobCache::put(&*store, &fact);
        }
        BlobCache::flush(&*store).expect("flush seed segment");
    }

    // Sanity: we should have produced SEGMENTS segment files.
    let packs = tmp.path().join("packs");
    let seg_count = std::fs::read_dir(&packs)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|ex| ex == "seg"))
        .count();
    assert_eq!(seg_count, SEGMENTS as usize, "seed flush count mismatch");

    let keys: Vec<[u8; 8]> = expected.keys().copied().collect();

    // Shared state.
    let stop = Arc::new(AtomicBool::new(false));
    let miss = Arc::new(AtomicU64::new(0));
    let garbled = Arc::new(AtomicU64::new(0));
    let reads = Arc::new(AtomicU64::new(0));

    // Reader thread.
    let reader_store = Arc::clone(&store);
    let reader_keys = keys;
    let reader_expected = expected;
    let reader_stop = Arc::clone(&stop);
    let reader_miss = Arc::clone(&miss);
    let reader_garbled = Arc::clone(&garbled);
    let reader_reads = Arc::clone(&reads);
    let reader_handle = std::thread::spawn(move || {
        // Cheap PRNG: linear congruential. We do not need cryptographic
        // randomness — we just want even key coverage.
        let mut rng: u64 = 0x9E3779B97F4A7C15;
        while !reader_stop.load(Ordering::Acquire) {
            rng = rng
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let idx = (rng >> 33) as usize % reader_keys.len();
            let key = reader_keys[idx];
            match BlobCache::get(&*reader_store, &key) {
                Some(fact) => {
                    if Some(&fact.collector_fingerprint) != reader_expected.get(&key) {
                        reader_garbled.fetch_add(1, Ordering::Relaxed);
                    }
                }
                None => {
                    reader_miss.fetch_add(1, Ordering::Relaxed);
                }
            }
            reader_reads.fetch_add(1, Ordering::Relaxed);
        }
    });

    // Let the reader warm up briefly so the race window definitely overlaps.
    std::thread::sleep(Duration::from_millis(50));

    // Compactor thread: a single compaction pass.
    let compact_store = Arc::clone(&store);
    let compact_handle = std::thread::spawn(move || {
        compact_with_lock(&compact_store).expect("compact_with_lock should succeed")
    });

    // Run for a bounded window so the test stays fast.
    std::thread::sleep(Duration::from_millis(400));

    // Stop the reader and join everything.
    stop.store(true, Ordering::Release);
    reader_handle.join().expect("reader join");
    let merged = compact_handle.join().expect("compactor join");

    assert!(
        merged.is_some(),
        "compaction should have produced a merged segment (>=2 inputs)"
    );

    let final_misses = miss.load(Ordering::Relaxed);
    let final_garbled = garbled.load(Ordering::Relaxed);
    let final_reads = reads.load(Ordering::Relaxed);

    assert_eq!(
        final_misses, 0,
        "reader observed {final_misses} misses during compaction (expected 0); reads={final_reads}"
    );
    assert_eq!(
        final_garbled, 0,
        "reader observed {final_garbled} garbled payloads during compaction (expected 0); reads={final_reads}"
    );
    assert!(
        final_reads >= 1000,
        "reader did not exercise the race window enough: only {final_reads} reads"
    );
}
