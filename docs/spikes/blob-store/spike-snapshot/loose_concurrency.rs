//! Multi-process concurrency stress for `LooseStore`.
//!
//! Modes:
//!   driver   — orchestrates: spawns N reader children + M writer children
//!              against the same store path, then verifies the final state.
//!   reader <path>   — repeatedly reads random keys for D seconds.
//!   writer <path> <id> <count>  — writes <count> keys deterministically.
//!
//! Run: `cargo run --bin concurrency -- driver`
//!
//! Verifies:
//!   1. Multiple processes can open the store simultaneously (no flock).
//!   2. Concurrent writes of distinct keys all land.
//!   3. Concurrent writes of the *same* key with the same bytes are safe.
//!   4. Readers running alongside writers see no errors (just maybe-not-yet hits).

use soll_blob_spike::LooseStore;
use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn key(writer_id: u32, seq: u32) -> [u8; 8] {
    let w = writer_id.to_le_bytes();
    let s = seq.to_le_bytes();
    [w[0], w[1], w[2], w[3], s[0], s[1], s[2], s[3]]
}

fn payload(writer_id: u32, seq: u32) -> Vec<u8> {
    format!("blob from writer={writer_id} seq={seq}").into_bytes()
}

fn role_writer(path: PathBuf, id: u32, count: u32) {
    let store = LooseStore::open(&path).expect("open writer");
    for seq in 0..count {
        store.put(&key(id, seq), &payload(id, seq))
            .expect("writer put");
    }
}

fn role_reader(path: PathBuf, deadline: Instant, writers: u32, count_per_writer: u32) {
    let store = LooseStore::open(&path).expect("open reader");
    let mut hits = 0u64;
    let mut misses = 0u64;
    let mut iters = 0u64;
    while Instant::now() < deadline {
        for w in 0..writers {
            for s in 0..count_per_writer {
                match store.get(&key(w, s)).expect("reader get") {
                    Some(bytes) => {
                        if bytes != payload(w, s) {
                            panic!("reader saw garbled bytes for w={w} s={s}");
                        }
                        hits += 1;
                    }
                    None => misses += 1,
                }
                iters += 1;
                if iters % 50_000 == 0 && Instant::now() >= deadline {
                    break;
                }
            }
        }
    }
    eprintln!("[reader] hits={hits} misses={misses}");
}

fn role_overlap_writer(path: PathBuf, id: u32, shared_count: u32) {
    // Every writer writes the *same* keys with the *same* bytes.
    // Tests idempotency under contention.
    let store = LooseStore::open(&path).expect("open overlap-writer");
    for seq in 0..shared_count {
        store.put(&key(0xFFFF_FFFF, seq), &payload(0xFFFF_FFFF, seq))
            .unwrap_or_else(|e| panic!("overlap writer {id} put seq={seq}: {e}"));
    }
}

fn role_driver() {
    let me = env::current_exe().expect("current_exe");
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let store_path = tmp.path().join("store");
    println!("[driver] store at {}", store_path.display());

    const WRITERS: u32 = 4;
    const PER_WRITER: u32 = 250;
    const READERS: u32 = 4;
    const OVERLAP_WRITERS: u32 = 4;
    const OVERLAP_COUNT: u32 = 100;
    const READ_DEADLINE_MS: u64 = 1500;

    let runtime_ms = READ_DEADLINE_MS.to_string();

    let mut children = Vec::new();

    // Distinct-key writers.
    for id in 0..WRITERS {
        let c = Command::new(&me)
            .args(["writer", store_path.to_str().unwrap(), &id.to_string(), &PER_WRITER.to_string()])
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn writer");
        children.push(("writer", c));
    }

    // Same-key (overlap) writers — exercises content-addressed idempotency.
    for id in 0..OVERLAP_WRITERS {
        let c = Command::new(&me)
            .args(["overlap-writer", store_path.to_str().unwrap(), &id.to_string(), &OVERLAP_COUNT.to_string()])
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn overlap-writer");
        children.push(("overlap-writer", c));
    }

    // Readers run for a fixed window, racing with writers.
    for _ in 0..READERS {
        let c = Command::new(&me)
            .args([
                "reader",
                store_path.to_str().unwrap(),
                &runtime_ms,
                &WRITERS.to_string(),
                &PER_WRITER.to_string(),
            ])
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn reader");
        children.push(("reader", c));
    }

    let mut failures = 0;
    for (role, mut c) in children {
        let status = c.wait().expect("wait");
        if !status.success() {
            eprintln!("[driver] {role} child failed: {status}");
            failures += 1;
        }
    }

    // Verify final state.
    let store = LooseStore::open(&store_path).expect("driver open");
    let mut missing_distinct = 0;
    for w in 0..WRITERS {
        for s in 0..PER_WRITER {
            let k = key(w, s);
            match store.get(&k).expect("driver get") {
                Some(bytes) if bytes == payload(w, s) => {}
                Some(_) => panic!("driver: garbled bytes at w={w} s={s}"),
                None => {
                    missing_distinct += 1;
                }
            }
        }
    }
    let mut missing_overlap = 0;
    for s in 0..OVERLAP_COUNT {
        let k = key(0xFFFF_FFFF, s);
        match store.get(&k).expect("driver overlap get") {
            Some(bytes) if bytes == payload(0xFFFF_FFFF, s) => {}
            Some(_) => panic!("driver: garbled overlap bytes at s={s}"),
            None => missing_overlap += 1,
        }
    }
    let total_keys = store.iter_keys().expect("driver iter").count();

    println!("[driver] child failures: {failures}");
    println!("[driver] distinct keys missing: {missing_distinct} / {}", WRITERS * PER_WRITER);
    println!("[driver] overlap keys missing: {missing_overlap} / {OVERLAP_COUNT}");
    println!("[driver] total keys present: {total_keys}");

    if failures != 0 || missing_distinct != 0 || missing_overlap != 0 {
        std::process::exit(1);
    }
    println!("[driver] OK");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("driver") | None => role_driver(),
        Some("writer") => {
            let path = PathBuf::from(&args[2]);
            let id: u32 = args[3].parse().expect("id");
            let count: u32 = args[4].parse().expect("count");
            role_writer(path, id, count);
        }
        Some("overlap-writer") => {
            let path = PathBuf::from(&args[2]);
            let id: u32 = args[3].parse().expect("id");
            let count: u32 = args[4].parse().expect("count");
            role_overlap_writer(path, id, count);
        }
        Some("reader") => {
            let path = PathBuf::from(&args[2]);
            let ms: u64 = args[3].parse().expect("runtime_ms");
            let writers: u32 = args[4].parse().expect("writers");
            let count_per_writer: u32 = args[5].parse().expect("count_per_writer");
            let deadline = Instant::now() + Duration::from_millis(ms);
            role_reader(path, deadline, writers, count_per_writer);
        }
        Some(other) => panic!("unknown role: {other}"),
    }
}
