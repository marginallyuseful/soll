//! Scenario: long-lived process flushing many small batches.
//! Without auto-compaction: segments grow unboundedly, get latency degrades.
//! With auto-compaction at threshold N: count stays bounded, latency stable.
//!
//! Drives both modes side-by-side and reports the curve.

use soll_blob_spike::compactor::maybe_compact;
use soll_blob_spike::SegmentStore;
use std::time::Instant;

fn key(s: u32) -> [u8; 8] { xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes() }
fn payload(s: u32) -> Vec<u8> {
    let b = s.to_le_bytes(); let mut v = Vec::with_capacity(256);
    while v.len() < 256 { v.extend_from_slice(&b); } v.truncate(256); v
}

fn count_segs(p: &std::path::Path) -> usize {
    std::fs::read_dir(p.join("packs")).unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().map(|x|x=="seg").unwrap_or(false))
        .count()
}

fn run(label: &str, threshold: Option<usize>) {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path();
    let store = SegmentStore::open(path).unwrap();

    println!("\n## {label}");
    println!("|  flush  | segs |  flush ms | get10k µs |");
    println!("|--------:|-----:|----------:|-----------:|");

    let total_flushes = 200u32;
    let per_flush = 50u32;
    for f in 0..total_flushes {
        for i in 0..per_flush { store.put(key(f * per_flush + i), payload(f * per_flush + i)); }
        let t0 = Instant::now();
        store.flush().unwrap();
        let flush_t = t0.elapsed();

        // Auto-compact after each flush (synchronous in the spike; would be
        // a background thread in production).
        if let Some(t) = threshold {
            let _ = maybe_compact(path, t).unwrap();
        }

        if f % 20 == 19 {
            // Sample: random get cost over the working set so far.
            let total_keys = (f + 1) * per_flush;
            let t0 = Instant::now();
            for i in 0..10_000u32 {
                let s = (i.wrapping_mul(2654435761)) % total_keys;
                let _ = store.get(&key(s));
            }
            let read_t = t0.elapsed();
            let segs = count_segs(path);
            println!("| {:7} | {:4} | {:>9} | {:>9} |",
                     f + 1, segs,
                     format!("{:.2}", flush_t.as_secs_f64() * 1000.0),
                     read_t.as_micros());
        }
        // tiny sleep so segment filenames (nanos) are unique
        std::thread::sleep(std::time::Duration::from_micros(1));
    }

    let final_segs = count_segs(path);
    println!("Final segment count: {final_segs}");
}

fn main() {
    println!("# 200 flushes × 50 entries = 10 000 keys total");
    run("WITHOUT auto-compaction", None);
    run("WITH auto-compaction at threshold=16", Some(16));
}
