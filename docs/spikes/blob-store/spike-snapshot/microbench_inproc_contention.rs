//! In-process parallel-put contention, mimicking rayon-driven fact collection.

use soll_blob_spike::SegmentStore;
use std::sync::Arc;
use std::thread;
use std::time::Instant;

fn key(s: u32) -> [u8; 8] { xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes() }
fn payload(s: u32) -> Vec<u8> {
    let b = s.to_le_bytes(); let mut v = Vec::with_capacity(512);
    while v.len() < 512 { v.extend_from_slice(&b); } v.truncate(512); v
}

fn run(threads: u32, per_thread: u32) {
    let tmp = tempfile::TempDir::new().unwrap();
    let store = Arc::new(SegmentStore::open(tmp.path()).unwrap());
    let t0 = Instant::now();
    let mut handles = Vec::new();
    for t in 0..threads {
        let s = Arc::clone(&store);
        handles.push(thread::spawn(move || {
            for i in 0..per_thread {
                let k = key(t * per_thread + i);
                s.put(k, payload(t * per_thread + i));
            }
        }));
    }
    for h in handles { h.join().unwrap(); }
    let put = t0.elapsed();
    let t0 = Instant::now();
    store.flush().unwrap();
    let flush = t0.elapsed();
    let total = threads * per_thread;
    println!("threads={:2} per_thread={:5} (total {:6}) -> put_phase={:>10?} ({:>5?} per put), flush={:?}",
             threads, per_thread, total, put, put / total, flush);
}

fn main() {
    println!("# In-process Mutex<Vec<pending>> contention");
    for &t in &[1u32, 2, 4, 8, 16] {
        run(t, 5_000);
    }
}
