//! SegmentStore microbench: write a session, read randomly.

use soll_blob_spike::SegmentStore;
use std::time::Instant;

const N: u32 = 5_000;
const M: u32 = 50_000;

fn key(s: u32) -> [u8; 8] { xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes() }
fn payload(s: u32) -> Vec<u8> {
    let b = s.to_le_bytes();
    let mut v = Vec::with_capacity(256);
    while v.len() < 256 { v.extend_from_slice(&b); }
    v.truncate(256); v
}

fn main() {
    let tmp = tempfile::TempDir::new().unwrap();
    let store = SegmentStore::open(tmp.path()).unwrap();

    // Write phase — buffer + single flush (matches current redb usage pattern).
    let t0 = Instant::now();
    for s in 0..N { store.put(key(s), payload(s)); }
    let put_time = t0.elapsed();
    let t0 = Instant::now();
    store.flush().unwrap();
    let flush_time = t0.elapsed();

    // Read phase — same store handle, warm.
    let t0 = Instant::now();
    let mut hit = 0u64;
    for i in 0..M {
        let s = (i.wrapping_mul(2654435761)) % N;
        if store.get(&key(s)).is_some() { hit += 1; }
    }
    let read_time = t0.elapsed();

    println!("Segment store ({N} blobs × 256 B):");
    println!("  put    × {N}      → {:?}  ({:?} per put, in-memory)", put_time, put_time / N);
    println!("  flush  × 1        → {:?}", flush_time);
    println!("  read   × {M}      → {:?}  ({:?} per get)  hits={hit}", read_time, read_time / M);

    // Re-open simulates a second process / cold start.
    drop(store);
    let t0 = Instant::now();
    let store2 = SegmentStore::open(tmp.path()).unwrap();
    let reopen = t0.elapsed();
    let t0 = Instant::now();
    let mut hit = 0u64;
    for s in 0..N { if store2.get(&key(s)).is_some() { hit += 1; } }
    let cold_read = t0.elapsed();
    println!("  re-open           → {:?} (mmap + index build)", reopen);
    println!("  read after reopen → {:?} ({:?} per get) hits={hit}", cold_read, cold_read / N);
}
