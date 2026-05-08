//! Compare flush granularities for the same total work.
//! 5000 entries written as 1 flush vs 10 vs 100 vs 1000 flushes.

use soll_blob_spike::SegmentStore;
use std::time::Instant;

fn key(s: u32) -> [u8; 8] { xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes() }
fn payload(s: u32) -> Vec<u8> {
    let b = s.to_le_bytes(); let mut v = Vec::with_capacity(256);
    while v.len() < 256 { v.extend_from_slice(&b); } v.truncate(256); v
}

fn run(label: &str, total: u32, flushes: u32) {
    let tmp = tempfile::TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();
    let per = total / flushes;
    let t0 = Instant::now();
    for f in 0..flushes {
        for i in 0..per { store.put(key(f * per + i), payload(f * per + i)); }
        store.flush().unwrap();
    }
    let write = t0.elapsed();
    // Reopen to simulate fresh process reading.
    drop(store);
    let t0 = Instant::now();
    let store = SegmentStore::open(tmp.path()).unwrap();
    let open = t0.elapsed();
    let t0 = Instant::now();
    let mut hit = 0u64;
    for i in 0..10_000u32 {
        let s = (i.wrapping_mul(2654435761)) % total;
        if store.get(&key(s)).is_some() { hit += 1; }
    }
    let read = t0.elapsed();
    println!("{:30} | flushes={:4} | per-flush={:5} | write={:>10?} | reopen={:>10?} | get10k={:>10?} | hits={}",
             label, flushes, per, write, open, read, hit);
}

fn main() {
    println!("# Same total work, different flush granularity (5000 entries, 256 B each)");
    run("1 big flush",     5000,    1);
    run("10 flushes",      5000,   10);
    run("100 flushes",     5000,  100);
    run("500 flushes",     5000,  500);
    run("1000 single-entry flushes", 5000, 1000);
}
