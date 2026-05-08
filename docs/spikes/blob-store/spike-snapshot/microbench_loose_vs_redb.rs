//! Warm-cache `get` microbench: loose-file vs redb.
//!
//! Populates each store with N=5000 blobs (8-byte key, ~256-byte payload),
//! then times M random reads of existing keys (warm page cache).

use soll_blob_spike::LooseStore;
use std::time::Instant;

fn make_payload(seed: u32) -> Vec<u8> {
    let mut v = Vec::with_capacity(256);
    let bytes = seed.to_le_bytes();
    while v.len() < 256 { v.extend_from_slice(&bytes); }
    v.truncate(256);
    v
}

fn key(seed: u32) -> [u8; 8] {
    let h = xxhash_rust::xxh3::xxh3_64(&seed.to_le_bytes()).to_le_bytes();
    h
}

const N: u32 = 5_000;
const M: u32 = 50_000;

fn main() {
    let tmp = tempfile::TempDir::new().unwrap();

    // ---- loose ----
    let loose_dir = tmp.path().join("loose");
    let loose = LooseStore::open(&loose_dir).unwrap();
    let t0 = Instant::now();
    for s in 0..N { loose.put(&key(s), &make_payload(s)).unwrap(); }
    let loose_write = t0.elapsed();

    // Drop OS page cache hint isn't portable; we just measure warm.
    let t0 = Instant::now();
    let mut hit = 0u64;
    for i in 0..M {
        let s = (i.wrapping_mul(2654435761)) % N;
        if loose.get(&key(s)).unwrap().is_some() { hit += 1; }
    }
    let loose_read = t0.elapsed();
    let loose_per = loose_read / M;
    println!("loose:  write {N} → {:?} ({:?} per put)", loose_write, loose_write / N);
    println!("loose:  read  {M} → {:?} ({:?} per get)  hits={hit}", loose_read, loose_per);

    // ---- redb (single-process baseline) ----
    let redb_path = tmp.path().join("blobs.redb");
    let db = redb::Database::create(&redb_path).unwrap();
    const T: redb::TableDefinition<&[u8], &[u8]> = redb::TableDefinition::new("t");
    let t0 = Instant::now();
    {
        let wt = db.begin_write().unwrap();
        {
            let mut tab = wt.open_table(T).unwrap();
            for s in 0..N {
                let k = key(s);
                let v = make_payload(s);
                tab.insert(k.as_slice(), v.as_slice()).unwrap();
            }
        }
        wt.commit().unwrap();
    }
    let redb_write = t0.elapsed();
    let t0 = Instant::now();
    let mut hit = 0u64;
    {
        let rt = db.begin_read().unwrap();
        let tab = rt.open_table(T).unwrap();
        for i in 0..M {
            let s = (i.wrapping_mul(2654435761)) % N;
            let k = key(s);
            if tab.get(k.as_slice()).unwrap().is_some() { hit += 1; }
        }
    }
    let redb_read = t0.elapsed();
    let redb_per = redb_read / M;
    println!("redb:   write {N} (single txn) → {:?}", redb_write);
    println!("redb:   read  {M} → {:?} ({:?} per get)  hits={hit}", redb_read, redb_per);

    println!();
    println!("ratio (loose/redb) per get: {:.2}x", loose_per.as_nanos() as f64 / redb_per.as_nanos() as f64);
}
