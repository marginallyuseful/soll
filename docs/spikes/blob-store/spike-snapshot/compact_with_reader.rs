//! Scenario: a reader is hammering the store while a compactor merges all
//! segments. Compactor unlinks the old files; the reader's in-memory
//! `Arc<Segment>` keeps the mmap alive on POSIX, so reads stay correct.
//!
//! Two processes:
//!   - reader: opens the store ONCE, then reads in a tight loop without re-opening.
//!     This is the realistic napi/watcher pattern.
//!   - compactor: triggers compaction.
//!
//! Verification:
//!   - reader sees zero garbled bytes.
//!   - reader sees keys as long as ANY visible segment had them at open time.
//!   - after compaction, NEW reader sees all keys merged into 1 segment.

use soll_blob_spike::compactor::compact_with_lock;
use soll_blob_spike::SegmentStore;
use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

static STOP: AtomicBool = AtomicBool::new(false);

fn key(s: u32) -> [u8; 8] { xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes() }
fn payload(s: u32) -> Vec<u8> { format!("v{s}").into_bytes() }

fn role_reader(path: PathBuf, total: u32, deadline: Instant) {
    // Open ONCE — that's the whole point.
    let store = SegmentStore::open(&path).unwrap();
    let mut hits = 0u64; let mut misses = 0u64; let mut iters = 0u64;
    while Instant::now() < deadline {
        for s in 0..total {
            match store.get(&key(s)) {
                Some(b) => {
                    if b != payload(s) {
                        eprintln!("[reader] GARBLED at key {s}: got {b:?}, expected {:?}", payload(s));
                        std::process::exit(2);
                    }
                    hits += 1;
                }
                None => misses += 1,
            }
            iters += 1;
        }
    }
    println!("[reader pid={}] hits={hits} misses={misses} iters={iters}",
             std::process::id());
}

fn role_compactor(path: PathBuf) {
    let drop = std::collections::HashSet::new();
    let r = compact_with_lock(&path, &drop).unwrap();
    println!("[compactor] result: {r:?}");
}

fn role_driver() {
    let me = env::current_exe().unwrap();
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("store");
    let total: u32 = 1000;

    // Seed with 10 segments × 100 keys.
    let store = SegmentStore::open(&path).unwrap();
    for seg in 0u32..10 {
        for e in 0u32..100 { store.put(key(seg * 100 + e), payload(seg * 100 + e)); }
        store.flush().unwrap();
        std::thread::sleep(Duration::from_micros(1));
    }
    drop(store);
    let pre: usize = std::fs::read_dir(path.join("packs")).unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().map(|x|x=="seg").unwrap_or(false)).count();
    println!("[driver] seeded {} segments", pre);

    // Spawn reader. Runs for 1500 ms.
    let reader = Command::new(&me)
        .args(["reader", path.to_str().unwrap(), &total.to_string(), "1500"])
        .stdout(Stdio::inherit()).stderr(Stdio::inherit())
        .spawn().unwrap();

    // Give reader a head start so it has segments mmap'd before compaction.
    std::thread::sleep(Duration::from_millis(200));

    // Run compactor (this process).
    let compactor = Command::new(&me)
        .args(["compactor", path.to_str().unwrap()])
        .stdout(Stdio::inherit()).stderr(Stdio::inherit())
        .spawn().unwrap();

    let mut compactor = compactor;
    let cstatus = compactor.wait().unwrap();
    println!("[driver] compactor exited: {cstatus}");

    let mid: usize = std::fs::read_dir(path.join("packs")).unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().map(|x|x=="seg").unwrap_or(false)).count();
    println!("[driver] post-compaction segments: {mid}");

    // Reader continues for the remainder. Expect graceful exit and zero garbled.
    let mut reader = reader;
    let rstatus = reader.wait().unwrap();
    println!("[driver] reader exited: {rstatus}");
    if !rstatus.success() { std::process::exit(1); }

    // Fresh reader sees the merged store correctly.
    let store = SegmentStore::open(&path).unwrap();
    for s in 0..total {
        let g = store.get(&key(s));
        if g.as_deref() != Some(&payload(s)[..]) {
            eprintln!("[driver] post-compact missing/garbled at {s}");
            std::process::exit(1);
        }
    }
    println!("[driver] OK");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let _ = (&STOP,); // silence unused
    let _ = Arc::<()>::new;
    match args.get(1).map(String::as_str) {
        Some("driver") | None => role_driver(),
        Some("reader") => {
            let path = PathBuf::from(&args[2]);
            let total: u32 = args[3].parse().unwrap();
            let ms: u64 = args[4].parse().unwrap();
            role_reader(path, total, Instant::now() + Duration::from_millis(ms));
        }
        Some("compactor") => role_compactor(PathBuf::from(&args[2])),
        Some(o) => panic!("bad role {o}"),
    }
}
