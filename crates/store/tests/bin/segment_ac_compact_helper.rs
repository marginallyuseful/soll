//! Helper binary for SEG-016 / SEG-017 acceptance tests.
//!
//! Two modes (selected by the first CLI argument):
//!
//! 1. `<store-root>` (default) — opens the store, calls
//!    `compactor::compact_with_lock`, prints one JSON line describing the
//!    outcome (`{pid, acquired, merged, error}`), exits. Used by AC-1's
//!    N-process race.
//!
//! 2. `--hold-lock <store-root>` — acquires `<root>/packs/.compact.lock`
//!    via `lock::try_acquire`, prints `LOCKED <pid>` to stdout (flushes
//!    explicitly so the parent can poll for it), then sleeps until killed.
//!    Used by AC-2 to set up a known live lock holder we can SIGKILL.

use soll_store::segment::compactor::compact_with_lock;
use soll_store::segment::lock::{try_acquire, LockOutcome};
use soll_store::segment::store::SegmentStore;
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: segment_ac_compact_helper [--hold-lock] <store-root>");
        std::process::exit(2);
    }

    if args[1] == "--hold-lock" {
        if args.len() < 3 {
            eprintln!("usage: segment_ac_compact_helper --hold-lock <store-root>");
            std::process::exit(2);
        }
        hold_lock_mode(&PathBuf::from(&args[2]));
        return;
    }

    compact_mode(&PathBuf::from(&args[1]));
}

fn compact_mode(root: &std::path::Path) {
    let pid = std::process::id();

    let store = match SegmentStore::open(root) {
        Ok(s) => s,
        Err(e) => {
            println!(r#"{{"pid":{pid},"acquired":false,"merged":null,"error":"open: {e}"}}"#);
            std::process::exit(1);
        }
    };

    match compact_with_lock(&store) {
        Ok(Some(path)) => {
            let p = path.display();
            println!(r#"{{"pid":{pid},"acquired":true,"merged":"{p}","error":null}}"#);
        }
        Ok(None) => {
            println!(r#"{{"pid":{pid},"acquired":false,"merged":null,"error":null}}"#);
        }
        Err(e) => {
            println!(r#"{{"pid":{pid},"acquired":false,"merged":null,"error":"compact: {e}"}}"#);
        }
    }
}

fn hold_lock_mode(root: &std::path::Path) {
    let packs_dir = root.join("packs");
    if let Err(e) = std::fs::create_dir_all(&packs_dir) {
        eprintln!("create packs dir failed: {e}");
        std::process::exit(1);
    }
    let lock_path = packs_dir.join(".compact.lock");

    let _guard = match try_acquire(&lock_path) {
        Ok(LockOutcome::Acquired(g)) => g,
        Ok(LockOutcome::HeldByLive(pid)) => {
            eprintln!("lock already held by PID {pid}; aborting helper");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("try_acquire failed: {e}");
            std::process::exit(1);
        }
    };

    // Signal parent that we now hold the lock.
    println!("LOCKED {}", std::process::id());
    std::io::stdout().flush().ok();

    // Block until the parent kills us. Use a long-sleep loop so we don't
    // burn CPU and so a stray SIGTERM (if any) still wakes us cleanly.
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}
