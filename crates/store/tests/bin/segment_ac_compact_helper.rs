//! Helper binary for SEG-016 / SEG-017 / SEG-020 acceptance tests.
//!
//! Modes (selected by the first CLI argument):
//!
//! 1. `<store-root>` — opens the store, calls `compactor::compact_with_lock`,
//!    prints one JSON line `{pid, acquired, merged, error}`, exits. SEG-016.
//!
//! 2. `--hold-lock <store-root>` — acquires `<root>/packs/.compact.lock`,
//!    prints `LOCKED <pid>` to stdout (flushed), then sleeps forever until
//!    killed. SEG-017.
//!
//! 3. `--write <store-root> <pid-seed> <count>` — writes `count` distinct
//!    facts whose keys are derived from `pid-seed` plus a fixed `count`-sized
//!    overlap range shared with peer writers. Exits with JSON
//!    `{pid, role:"writer", written:<N>}`. SEG-020.
//!
//! 4. `--read <store-root> <count> <deadline-ms> <pid-seeds-csv>` —
//!    polls every expected key from `pid-seeds-csv` writers (plus the
//!    overlap range) using `get_with_retry`, until either all are seen
//!    or the deadline elapses. Exits with JSON
//!    `{pid, role:"reader", missing:[hex,...], mismatched:[hex,...]}`.
//!    SEG-020.

use soll_store::segment::compactor::compact_with_lock;
use soll_store::segment::lock::{try_acquire, LockOutcome};
use soll_store::segment::store::SegmentStore;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Range of overlapping keys every writer also writes. Content-addressing
/// guarantees deterministic bytes so two writers writing the same overlap
/// key produce identical content_hash + collector_fingerprint.
const OVERLAP_BASE: u64 = 0xFFFF_0000;
const OVERLAP_LEN: u64 = 16;

fn key_for(pid_seed: u32, i: u64) -> [u8; 8] {
    // pid_seed in upper 4 bytes, sequence in lower 4 bytes — guarantees
    // disjoint key spaces per writer for the "distinct" half.
    let mut k = [0u8; 8];
    k[..4].copy_from_slice(&pid_seed.to_le_bytes());
    k[4..].copy_from_slice(&(i as u32).to_le_bytes());
    k
}

fn overlap_key(i: u64) -> [u8; 8] {
    (OVERLAP_BASE + i).to_le_bytes()
}

fn make_fact(key: [u8; 8]) -> CachedFileFact {
    CachedFileFact {
        // Path is deterministic from key so two writers producing the same
        // overlap key produce byte-identical postcard payloads.
        path: format!("k/{:016x}.ts", u64::from_le_bytes(key)),
        content_hash: key,
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xAA; 8],
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: segment_ac_compact_helper [--hold-lock|--write|--read] <store-root> ...");
        std::process::exit(2);
    }

    match args[1].as_str() {
        "--hold-lock" => {
            if args.len() < 3 {
                eprintln!("usage: --hold-lock <store-root>");
                std::process::exit(2);
            }
            hold_lock_mode(&PathBuf::from(&args[2]));
        }
        "--write" => {
            if args.len() < 5 {
                eprintln!("usage: --write <store-root> <pid-seed> <count>");
                std::process::exit(2);
            }
            write_mode(
                &PathBuf::from(&args[2]),
                args[3].parse().expect("pid-seed u32"),
                args[4].parse().expect("count u64"),
            );
        }
        "--read" => {
            if args.len() < 6 {
                eprintln!("usage: --read <store-root> <count> <deadline-ms> <pid-seeds-csv>");
                std::process::exit(2);
            }
            read_mode(
                &PathBuf::from(&args[2]),
                args[3].parse().expect("count u64"),
                args[4].parse().expect("deadline-ms u64"),
                &args[5],
            );
        }
        _ => compact_mode(&PathBuf::from(&args[1])),
    }
}

fn compact_mode(root: &Path) {
    let pid = std::process::id();
    let store = match SegmentStore::open(root) {
        Ok(s) => s,
        Err(e) => {
            println!(r#"{{"pid":{pid},"acquired":false,"merged":null,"error":"open: {e}"}}"#);
            std::process::exit(1);
        }
    };
    match compact_with_lock(&store) {
        Ok(Some(path)) => println!(
            r#"{{"pid":{pid},"acquired":true,"merged":"{}","error":null}}"#,
            path.display()
        ),
        Ok(None) => println!(r#"{{"pid":{pid},"acquired":false,"merged":null,"error":null}}"#),
        Err(e) => {
            println!(r#"{{"pid":{pid},"acquired":false,"merged":null,"error":"compact: {e}"}}"#)
        }
    }
}

fn hold_lock_mode(root: &Path) {
    let packs_dir = root.join("packs");
    if let Err(e) = std::fs::create_dir_all(&packs_dir) {
        eprintln!("create packs dir failed: {e}");
        std::process::exit(1);
    }
    let lock_path = packs_dir.join(".compact.lock");

    let _guard = match try_acquire(&lock_path) {
        Ok(LockOutcome::Acquired(g)) => g,
        Ok(LockOutcome::HeldByLive(pid)) => {
            eprintln!("lock already held by PID {pid}");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("try_acquire failed: {e}");
            std::process::exit(1);
        }
    };

    println!("LOCKED {}", std::process::id());
    std::io::stdout().flush().ok();
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn write_mode(root: &Path, pid_seed: u32, count: u64) {
    let pid = std::process::id();
    let store = SegmentStore::open(root).expect("open store");
    let mut written = 0u64;

    // Distinct keys for this writer.
    for i in 0..count {
        BlobCache::put(&*store, &make_fact(key_for(pid_seed, i)));
        written += 1;
    }
    // Overlap range — all writers also write these.
    for i in 0..OVERLAP_LEN {
        BlobCache::put(&*store, &make_fact(overlap_key(i)));
        written += 1;
    }
    BlobCache::flush(&*store).expect("flush");

    println!(r#"{{"pid":{pid},"role":"writer","written":{written}}}"#);
}

fn read_mode(root: &Path, count: u64, deadline_ms: u64, seeds_csv: &str) {
    let pid = std::process::id();
    let store = SegmentStore::open(root).expect("open store");

    let seeds: Vec<u32> = seeds_csv
        .split(',')
        .map(|s| s.trim().parse().expect("pid-seed u32"))
        .collect();

    // Expected key set: distinct(per-seed) ∪ overlap.
    let mut expected: Vec<[u8; 8]> = Vec::new();
    for &seed in &seeds {
        for i in 0..count {
            expected.push(key_for(seed, i));
        }
    }
    for i in 0..OVERLAP_LEN {
        expected.push(overlap_key(i));
    }

    let deadline = Instant::now() + Duration::from_millis(deadline_ms);
    let mut missing: Vec<[u8; 8]> = Vec::new();
    let mut mismatched: Vec<[u8; 8]> = Vec::new();
    let mut remaining: Vec<[u8; 8]> = expected.clone();

    while !remaining.is_empty() && Instant::now() < deadline {
        remaining.retain(|key| {
            match store.get_with_retry(key) {
                Ok(Some(_payload)) => false, // got it, drop from remaining
                Ok(None) => true,            // try again
                Err(_) => true,
            }
        });
        if !remaining.is_empty() {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    missing.extend(remaining.iter().copied());

    // Validate fingerprint equality on the keys we did get.
    for key in expected {
        if missing.contains(&key) {
            continue;
        }
        if let Ok(Some(payload)) = store.get_with_retry(&key) {
            if let Ok(fact) = postcard::from_bytes::<CachedFileFact>(&payload) {
                if fact.content_hash != key {
                    mismatched.push(key);
                }
            } else {
                mismatched.push(key);
            }
        }
    }

    // Hex chars are [0-9a-f] only — no JSON escaping needed.
    let to_hex = |k: &[u8; 8]| -> String { k.iter().map(|b| format!("{b:02x}")).collect() };
    let join_quoted = |items: &[[u8; 8]]| -> String {
        let mut s = String::from("[");
        for (i, k) in items.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            s.push('"');
            s.push_str(&to_hex(k));
            s.push('"');
        }
        s.push(']');
        s
    };

    println!(
        r#"{{"pid":{pid},"role":"reader","missing":{},"mismatched":{}}}"#,
        join_quoted(&missing),
        join_quoted(&mismatched)
    );
}
