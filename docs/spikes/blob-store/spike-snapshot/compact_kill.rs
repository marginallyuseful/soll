//! Scenario: SIGKILL a compactor mid-run.
//! Expected:
//!   - No corruption.
//!   - At most a leftover `*.tmp` and possibly a leftover `.compact.lock`.
//!   - Next compactor cleans up and produces a correct merged segment.
//!   - Final read sees every original key.

use soll_blob_spike::compactor::{compact_with_lock, sweep_stale_temps};
use soll_blob_spike::SegmentStore;
use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn key(s: u32) -> [u8; 8] { xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes() }

fn payload_big(s: u32) -> Vec<u8> {
    // Big payload makes compaction take long enough to interrupt.
    let mut v = Vec::with_capacity(8192);
    let bytes = s.to_le_bytes();
    while v.len() < 8192 { v.extend_from_slice(&bytes); }
    v
}

fn role_compactor(path: PathBuf) {
    // Just call the lib; no sleep — the parent times the SIGKILL based on
    // expected duration. Since we made payloads big, we have a window.
    let drop = std::collections::HashSet::new();
    let _ = compact_with_lock(&path, &drop);
    eprintln!("[compactor] finished naturally");
}

fn role_driver() {
    let me = env::current_exe().unwrap();
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("store");

    // Seed 32 segments × 200 entries × 8 KB = ~50 MB total. Compaction will
    // take long enough that SIGKILL after 5 ms is very likely mid-write.
    let store = SegmentStore::open(&path).unwrap();
    for seg in 0u32..32 {
        for e in 0u32..200 {
            let s = seg * 200 + e;
            store.put(key(s), payload_big(s));
        }
        store.flush().unwrap();
        std::thread::sleep(Duration::from_micros(1));
    }
    drop(store);
    let pre = std::fs::read_dir(path.join("packs")).unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().map(|x|x=="seg").unwrap_or(false)).count();
    println!("[driver] seeded {pre} segments × 200 × 8 KB ≈ {} MB", pre * 200 * 8 / 1024);

    // Spawn compactor and SIGKILL it.
    let child = Command::new(&me).args(["compactor", path.to_str().unwrap()])
        .stdout(Stdio::inherit()).stderr(Stdio::inherit()).spawn().unwrap();
    let pid = child.id();
    std::thread::sleep(Duration::from_millis(25));
    unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
    let mut child = child;
    let status = child.wait().unwrap();
    println!("[driver] compactor killed: {status:?}");

    // Inspect crime scene.
    let crime: Vec<String> = std::fs::read_dir(path.join("packs")).unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    let tmp_count = crime.iter().filter(|n| n.ends_with(".tmp")).count();
    let seg_count = crime.iter().filter(|n| n.ends_with(".seg")).count();
    let lock_present = crime.iter().any(|n| n == ".compact.lock");
    println!("[driver] post-kill: {} .seg, {} .tmp, lockfile={}",
             seg_count, tmp_count, lock_present);

    // Now ask the next compactor to clean up.
    let drop = std::collections::HashSet::new();
    let t0 = Instant::now();
    let result = compact_with_lock(&path, &drop).unwrap();
    let took = t0.elapsed();
    println!("[driver] recovery compaction: {:?} in {:?}", result.is_some(), took);

    // Verify .tmp was swept.
    let after_tmp = std::fs::read_dir(path.join("packs")).unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().map(|x|x=="tmp").unwrap_or(false)).count();
    let after_seg = std::fs::read_dir(path.join("packs")).unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().map(|x|x=="seg").unwrap_or(false)).count();
    println!("[driver] post-recovery: {} .seg, {} .tmp", after_seg, after_tmp);

    // Verify correctness: every original key recoverable.
    let store = SegmentStore::open(&path).unwrap();
    let mut missing = 0;
    for s in 0u32..(32 * 200) {
        match store.get(&key(s)) {
            Some(b) if b == payload_big(s) => {},
            Some(_) => panic!("garbled at {s}"),
            None => missing += 1,
        }
    }
    println!("[driver] missing keys after recovery: {missing} / {}", 32 * 200);
    if missing != 0 || after_tmp != 0 { std::process::exit(1); }
    println!("[driver] OK");

    // Sanity: also exercise sweep_stale_temps explicitly.
    let _ = sweep_stale_temps(&path.join("packs"));
}

fn main() {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("driver") | None => role_driver(),
        Some("compactor") => role_compactor(PathBuf::from(&args[2])),
        Some(o) => panic!("bad role {o}"),
    }
}
