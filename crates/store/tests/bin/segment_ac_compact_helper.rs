//! Helper binary for SEG-016/SEG-017 acceptance tests.
//!
//! Spawned by tests that need to race multiple processes against the same
//! segment-store compaction lock. Takes the store root as a CLI argument,
//! calls `compact_with_lock`, and prints a single JSON line to stdout
//! describing the outcome.
//!
//! JSON shape: `{"pid":N,"acquired":bool,"merged":"<path-or-null>","error":"<msg-or-null>"}`
//!
//! The test parent process spawns N of these in parallel and asserts the
//! win/bail distribution + that the lockfile is unlinked when the holder
//! drops the LockGuard.

use soll_store::segment::compactor::compact_with_lock;
use soll_store::segment::store::SegmentStore;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: segment_ac_compact_helper <store-root>");
        std::process::exit(2);
    }
    let root = std::path::PathBuf::from(&args[1]);
    let pid = std::process::id();

    // Open the store. Any error here is a setup bug, not part of the race.
    let store = match SegmentStore::open(&root) {
        Ok(s) => s,
        Err(e) => {
            println!(r#"{{"pid":{pid},"acquired":false,"merged":null,"error":"open: {e}"}}"#);
            std::process::exit(1);
        }
    };

    match compact_with_lock(&store) {
        Ok(Some(path)) => {
            // Acquired and produced a merged segment.
            let p = path.display();
            println!(r#"{{"pid":{pid},"acquired":true,"merged":"{p}","error":null}}"#);
        }
        Ok(None) => {
            // Either we bailed because the lock was held by a live peer, OR
            // we acquired but there were <2 segments to merge. The test
            // pre-populates >=2 so in practice this means "bailed".
            println!(r#"{{"pid":{pid},"acquired":false,"merged":null,"error":null}}"#);
        }
        Err(e) => {
            println!(r#"{{"pid":{pid},"acquired":false,"merged":null,"error":"compact: {e}"}}"#);
        }
    }
}
