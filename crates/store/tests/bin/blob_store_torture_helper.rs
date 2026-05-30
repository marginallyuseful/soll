//! Helper subprocess for the multi-process torture test
//! (`tests/blob_store_torture.rs`). Spawned with one of three roles:
//!
//! - `writer <dir> <start_key> <count>` — puts `count` facts starting at
//!   `start_key`, then flushes. Exits 0 on success.
//! - `reader <dir> <expect_min> <expect_max>` — reads keys
//!   `expect_min..expect_max`, asserts each round-trips. Exits 0 on
//!   success, 1 on any miss.
//! - `count <dir>` — prints `BlobStore::count()` to stdout. Exits 0.
//!
//! All subprocesses open the same LMDB env directory passed via argv,
//! which is the configuration we need to validate: N processes sharing
//! one cache without `DatabaseAlreadyOpen`.

use std::path::PathBuf;

use soll_store::blob_store::BlobStore;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};

fn fact(key: u64) -> CachedFileFact {
    CachedFileFact {
        path: format!("k/{key:016x}.ts"),
        content_hash: key.to_le_bytes(),
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xCD; 8],
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let role = args.get(1).map(String::as_str).unwrap_or("");
    let dir: PathBuf = args.get(2).expect("dir argv").into();

    match role {
        "writer" => {
            let start: u64 = args[3].parse().expect("start_key");
            let count: u64 = args[4].parse().expect("count");
            let store = BlobStore::open(dir).expect("open writer");
            for i in 0..count {
                store.put(&fact(start + i));
            }
            store.flush().expect("flush");
            std::process::exit(0);
        }
        "reader" => {
            let lo: u64 = args[3].parse().expect("expect_min");
            let hi: u64 = args[4].parse().expect("expect_max");
            let store = BlobStore::open(dir).expect("open reader");
            let mut misses = 0u64;
            for i in lo..hi {
                match store.get(&i.to_le_bytes()) {
                    Some(f) => {
                        assert_eq!(f.content_hash, i.to_le_bytes());
                    }
                    None => misses += 1,
                }
            }
            if misses > 0 {
                eprintln!("misses: {misses}");
                std::process::exit(1);
            }
        }
        "count" => {
            let store = BlobStore::open(dir).expect("open count");
            let n = store.count().expect("count");
            println!("{n}");
        }
        other => {
            eprintln!("unknown role: {other:?}");
            std::process::exit(2);
        }
    }
}
