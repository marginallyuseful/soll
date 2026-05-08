//! Compaction throughput + deletion-via-compaction.
//!
//! Compaction reads N old segments, writes one new one excluding deleted keys,
//! then unlinks the old ones. This is the only fundamentally-different operation
//! vs redb (where delete is in-place under a write txn).

use soll_blob_spike::{SegmentStore, segment::compact};
use std::time::Instant;

fn key(s: u32) -> [u8; 8] { xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes() }
fn payload(s: u32) -> Vec<u8> {
    let b = s.to_le_bytes(); let mut v = Vec::with_capacity(256);
    while v.len() < 256 { v.extend_from_slice(&b); } v.truncate(256); v
}

fn main() {
    println!("# Compaction throughput");
    println!();
    println!("|  N segs | entries/seg |  total | compact time | post-compact get x10k |");
    println!("|--------:|------------:|-------:|-------------:|-----------------------:|");

    for &(n_segs, per_seg) in &[(4u32, 1_250u32), (16, 1_250), (64, 1_250), (8, 6_250)] {
        let tmp = tempfile::TempDir::new().unwrap();
        let path = tmp.path();
        let total = n_segs * per_seg;

        for seg in 0..n_segs {
            let store = SegmentStore::open(path).unwrap();
            for e in 0..per_seg {
                let s = seg * per_seg + e;
                store.put(key(s), payload(s));
            }
            store.flush().unwrap();
            std::thread::sleep(std::time::Duration::from_micros(1));
        }

        // Run compaction: merge all into one, delete 10% (every 10th key).
        let drop_keys: std::collections::HashSet<[u8; 8]> =
            (0..total).step_by(10).map(key).collect();

        let t0 = Instant::now();
        let new_seg = compact(path, &drop_keys).unwrap();
        let t = t0.elapsed();

        // Check compaction result.
        let store = SegmentStore::open(path).unwrap();
        let t0 = Instant::now();
        let mut hit = 0u64;
        for i in 0..10_000u32 {
            let s = (i.wrapping_mul(2654435761)) % total;
            if store.get(&key(s)).is_some() { hit += 1; }
        }
        let warm = t0.elapsed();

        println!("| {:7} | {:11} | {:6} | {:>12?} | {:>21?} | (kept {} files, hits {})",
                 n_segs, per_seg, total, t, warm,
                 std::fs::read_dir(path.join("packs")).unwrap()
                    .filter(|e| e.as_ref().unwrap().path().extension().map(|x|x=="seg").unwrap_or(false))
                    .count(),
                 hit);
        let _ = new_seg;
    }
}
