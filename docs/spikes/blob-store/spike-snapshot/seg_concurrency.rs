//! Multi-process concurrency stress for SegmentStore.

use soll_blob_spike::SegmentStore;
use std::env;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn key(w: u32, s: u32) -> [u8; 8] {
    let a = w.to_le_bytes(); let b = s.to_le_bytes();
    [a[0],a[1],a[2],a[3],b[0],b[1],b[2],b[3]]
}
fn payload(w: u32, s: u32) -> Vec<u8> { format!("w={w} s={s}").into_bytes() }

fn role_writer(path: PathBuf, id: u32, count: u32) {
    let store = SegmentStore::open(&path).unwrap();
    for s in 0..count { store.put(key(id, s), payload(id, s)); }
    store.flush().unwrap();
}

fn role_reader(path: PathBuf, deadline: Instant, writers: u32, count_per_writer: u32) {
    let store = SegmentStore::open(&path).unwrap();
    let mut hits = 0u64; let mut misses = 0u64;
    while Instant::now() < deadline {
        for w in 0..writers {
            for s in 0..count_per_writer {
                match store.get_with_retry(&key(w, s)).unwrap() {
                    Some(bytes) => {
                        if bytes != payload(w, s) {
                            panic!("garbled bytes w={w} s={s}");
                        }
                        hits += 1;
                    }
                    None => misses += 1,
                }
            }
        }
    }
    eprintln!("[reader] hits={hits} misses={misses}");
}

fn role_overlap_writer(path: PathBuf, _id: u32, n: u32) {
    let store = SegmentStore::open(&path).unwrap();
    for s in 0..n { store.put(key(0xFFFF_FFFF, s), payload(0xFFFF_FFFF, s)); }
    store.flush().unwrap();
}

fn role_driver() {
    let me = env::current_exe().unwrap();
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("store");

    const WRITERS: u32 = 4;
    const PER_WRITER: u32 = 250;
    const READERS: u32 = 4;
    const OVERLAP_WRITERS: u32 = 4;
    const OVERLAP_COUNT: u32 = 100;
    const READ_MS: u64 = 1500;

    let mut children = Vec::new();
    for id in 0..WRITERS {
        children.push(Command::new(&me).args(["writer", path.to_str().unwrap(), &id.to_string(), &PER_WRITER.to_string()])
            .stdout(Stdio::inherit()).stderr(Stdio::inherit()).spawn().unwrap());
    }
    for id in 0..OVERLAP_WRITERS {
        children.push(Command::new(&me).args(["overlap-writer", path.to_str().unwrap(), &id.to_string(), &OVERLAP_COUNT.to_string()])
            .stdout(Stdio::inherit()).stderr(Stdio::inherit()).spawn().unwrap());
    }
    for _ in 0..READERS {
        children.push(Command::new(&me).args(["reader", path.to_str().unwrap(), &READ_MS.to_string(), &WRITERS.to_string(), &PER_WRITER.to_string()])
            .stdout(Stdio::inherit()).stderr(Stdio::inherit()).spawn().unwrap());
    }

    let mut failures = 0;
    for mut c in children { if !c.wait().unwrap().success() { failures += 1; } }

    let store = SegmentStore::open(&path).unwrap();
    let mut missing_distinct = 0;
    for w in 0..WRITERS { for s in 0..PER_WRITER {
        match store.get(&key(w, s)) {
            Some(b) if b == payload(w, s) => {},
            Some(_) => panic!("garbled distinct"),
            None => missing_distinct += 1,
        }
    }}
    let mut missing_overlap = 0;
    for s in 0..OVERLAP_COUNT {
        match store.get(&key(0xFFFF_FFFF, s)) {
            Some(b) if b == payload(0xFFFF_FFFF, s) => {},
            Some(_) => panic!("garbled overlap"),
            None => missing_overlap += 1,
        }
    }

    let segs_on_disk = std::fs::read_dir(path.join("packs")).unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "seg").unwrap_or(false))
        .count();

    println!("[driver] failures={failures}, missing_distinct={missing_distinct}/{}, missing_overlap={missing_overlap}/{OVERLAP_COUNT}",
             WRITERS * PER_WRITER);
    println!("[driver] segments on disk: {segs_on_disk} (expect {})", WRITERS + OVERLAP_WRITERS);
    if failures != 0 || missing_distinct != 0 || missing_overlap != 0 { std::process::exit(1); }
    println!("[driver] OK");
}

fn main() {
    let args: Vec<String> = env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("driver") | None => role_driver(),
        Some("writer") => role_writer(PathBuf::from(&args[2]), args[3].parse().unwrap(), args[4].parse().unwrap()),
        Some("overlap-writer") => role_overlap_writer(PathBuf::from(&args[2]), args[3].parse().unwrap(), args[4].parse().unwrap()),
        Some("reader") => {
            let deadline = Instant::now() + Duration::from_millis(args[3].parse().unwrap());
            role_reader(PathBuf::from(&args[2]), deadline, args[4].parse().unwrap(), args[5].parse().unwrap());
        }
        Some(o) => panic!("bad role {o}"),
    }
}
