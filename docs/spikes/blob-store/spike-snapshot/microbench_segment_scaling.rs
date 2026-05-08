//! Patterns the original microbench did NOT cover:
//!   - iteration / count over all keys (for GC mark)
//!   - get scaling with segment count (long-lived process)
//!   - open + index-build cost scaling with segment count (cold start)
//!   - reprepare-on-miss cost vs segment count
//!   - delete via compaction-with-filter
//!
//! Goal: stress-test the cases the segment store may struggle with.

use soll_blob_spike::SegmentStore;
use std::time::Instant;

fn key(s: u32) -> [u8; 8] {
    xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes()
}
fn payload(s: u32) -> Vec<u8> {
    let b = s.to_le_bytes();
    let mut v = Vec::with_capacity(256);
    while v.len() < 256 { v.extend_from_slice(&b); }
    v.truncate(256); v
}

fn main() {
    println!("# Pattern: scaling with segment count");
    println!();
    println!("|  segments | total entries |  open+index | get x10k warm | reprepare |");
    println!("|----------:|--------------:|------------:|--------------:|----------:|");

    for &seg_count in &[1u32, 4, 16, 64, 256] {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path();
        let entries_per_seg = 5_000u32 / seg_count.max(1);
        let total = seg_count * entries_per_seg;

        // Populate `seg_count` segments, each with `entries_per_seg` distinct entries.
        for seg in 0..seg_count {
            let store = SegmentStore::open(path).unwrap();
            for e in 0..entries_per_seg {
                let s = seg * entries_per_seg + e;
                store.put(key(s), payload(s));
            }
            store.flush().unwrap();
            // Force a fresh process-like state by dropping immediately.
            drop(store);
            // Sleep a tiny bit so segment filenames (nanos-based) are unique.
            std::thread::sleep(std::time::Duration::from_micros(1));
        }

        // Cold open + index build (simulates a fresh process).
        let t0 = Instant::now();
        let store = SegmentStore::open(path).unwrap();
        let open = t0.elapsed();

        // Warm random gets.
        let t0 = Instant::now();
        let mut hit = 0u64;
        for i in 0..10_000u32 {
            let s = (i.wrapping_mul(2654435761)) % total;
            if store.get(&key(s)).is_some() { hit += 1; }
        }
        let warm_get = t0.elapsed();

        // reprepare cost (no-op since we already have all segments — but exercises the dir scan).
        let t0 = Instant::now();
        store.reprepare().unwrap();
        let reprepare = t0.elapsed();

        println!("| {:9} | {:13} | {:>11?} | {:>13?} | {:>9?} | (hits {})",
            seg_count, total, open, warm_get, reprepare, hit);
    }

    println!();
    println!("# Pattern: iteration over all keys (GC mark phase)");
    println!();
    let tmp = tempfile::TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();
    for s in 0..50_000u32 { store.put(key(s), payload(s)); }
    store.flush().unwrap();

    // Reopen to mimic GC running in a fresh process.
    drop(store);
    let store = SegmentStore::open(tmp.path()).unwrap();

    // Snapshot the merged index in a way analogous to what `keys_not_in` would do.
    let t0 = Instant::now();
    let n = store.iter_all_keys().len();
    let iter = t0.elapsed();
    println!("  iter all 50k keys (single segment): {:?}  (count={n})", iter);
}
