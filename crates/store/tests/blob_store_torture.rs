//! Torture / stress tests for `BlobStore` aimed at finding bugs.
//!
//! Each test probes a specific suspicion. The intent is *not* to drive
//! implementation; it is to *characterise* existing behaviour against
//! a series of adversarial inputs, so we can either prove the
//! implementation safe or document where it leaks data / panics / hangs.

use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use soll_store::blob_store::BlobStore;
use soll_store::traits::BlobCache;
use soll_store::types::{CachedFileCategory, CachedFileFact, CachedLanguage};
use tempfile::TempDir;

fn fact(key: u64, path: &str) -> CachedFileFact {
    CachedFileFact {
        path: path.to_owned(),
        content_hash: key.to_le_bytes(),
        category: CachedFileCategory::Source(CachedLanguage::TypeScript),
        imports: vec![],
        exports: vec![],
        dynamic_imports: vec![],
        annotations: vec![],
        collector_fingerprint: [0xCD; 8],
    }
}

// ────────────────────────────────────────────────────────────────────────────
// Suspicion A — data loss on drop without flush.
//
// `flush()` drains `pending` *before* the commit. If a process exits or
// panics between `put()` calls and a successful `flush()`, the buffered
// entries are lost. This is the expected behaviour ("flush() is the
// commit point") but it deserves an explicit regression test so the
// boundary is documented and any future "auto-flush on drop" attempt
// has a test to negotiate with.
// ────────────────────────────────────────────────────────────────────────────

#[test]
fn put_without_flush_then_drop_loses_pending_entries() {
    let tmp = TempDir::new().unwrap();
    let path: PathBuf = tmp.path().join("blobs");

    {
        let store = BlobStore::open(path.clone()).expect("open");
        store.put(&fact(1, "lost.ts"));
        // Drop without flush — simulates panic, SIGKILL, or accidental
        // forgotten flush at end of a build path.
    }

    let store2 = BlobStore::open(path).expect("reopen");
    assert!(
        store2.get(&1u64.to_le_bytes()).is_none(),
        "unflushed entry must not be visible after drop+reopen"
    );
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion B — multi-thread put() must not drop or corrupt entries.
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn many_threads_put_then_single_flush_persists_all_entries() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(BlobStore::open(tmp.path().join("blobs")).expect("open"));

    const THREADS: u64 = 16;
    const PER_THREAD: u64 = 1_000;

    let barrier = Arc::new(Barrier::new(THREADS as usize));
    let mut handles = Vec::new();
    for t in 0..THREADS {
        let store = store.clone();
        let barrier = barrier.clone();
        handles.push(thread::spawn(move || {
            barrier.wait();
            for i in 0..PER_THREAD {
                let key = t * PER_THREAD + i;
                store.put(&fact(key, &format!("t{t}/{i}.ts")));
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    store.flush().expect("flush");

    let mut missing = 0u64;
    for key in 0..(THREADS * PER_THREAD) {
        if store.get(&key.to_le_bytes()).is_none() {
            missing += 1;
        }
    }
    assert_eq!(missing, 0, "every put before flush must round-trip");
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion C — concurrent flush() from two threads.
//
// Both threads do `mem::take` on the pending vec; the writer-txn serializes
// at LMDB level. The risk is that one drains, gets the write lock, and
// commits while the other drained an empty vec and exits early — i.e. all
// entries land in LMDB but only via one path. Or, more interestingly, a
// race in the Mutex protocol that loses entries.
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn concurrent_flush_does_not_lose_entries() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(BlobStore::open(tmp.path().join("blobs")).expect("open"));

    const N: u64 = 5_000;
    for i in 0..N {
        store.put(&fact(i, "x.ts"));
    }

    // Race two flush() calls.
    let s1 = store.clone();
    let s2 = store.clone();
    let h1 = thread::spawn(move || s1.flush());
    let h2 = thread::spawn(move || s2.flush());
    h1.join().unwrap().expect("flush 1");
    h2.join().unwrap().expect("flush 2");

    // Verify against the same handle to avoid the one-env-per-process rule
    // (covered separately by Suspicion E). The point of this test is the
    // concurrent-flush race, not env re-open.
    let mut missing = 0u64;
    for i in 0..N {
        if store.get(&i.to_le_bytes()).is_none() {
            missing += 1;
        }
    }
    assert_eq!(missing, 0, "concurrent flushes must not lose entries");
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion E — second BlobStore::open on the same dir from the same
// process. LMDB documents this as undefined behaviour; heed should
// refuse with an error. Discovered while debugging the C-test failure:
// the second open fails fast (good).
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn second_open_in_same_process_returns_none_or_succeeds_but_does_not_corrupt() {
    let tmp = TempDir::new().unwrap();
    let path: PathBuf = tmp.path().join("blobs");

    let first = BlobStore::open(path.clone()).expect("first open");
    first.put(&fact(1, "a.ts"));
    first.flush().expect("flush");

    // Either heed refuses (None) or heed dedups internally and returns a
    // sibling handle. Both outcomes are acceptable; what we forbid is
    // *silently corrupt state* (e.g. a handle that returns garbage). If
    // the second open succeeds, it must see the same data.
    match BlobStore::open(path) {
        None => {
            eprintln!("second open returned None (heed refuses) -- safe");
        }
        Some(second) => {
            let v = second.get(&1u64.to_le_bytes());
            assert!(
                v.is_some(),
                "second handle in same process must observe committed data"
            );
            eprintln!("second open succeeded; heed dedup'd the env");
        }
    }
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion D — get() during flush() must not block, panic, or return
// inconsistent results.
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn reads_during_concurrent_flush_observe_committed_seed() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(BlobStore::open(tmp.path().join("blobs")).expect("open"));

    store.put(&fact(0, "seed.ts"));
    store.flush().expect("flush seed");

    for i in 1..10_000u64 {
        store.put(&fact(i, "x.ts"));
    }

    let store_r = store.clone();
    let reader = thread::spawn(move || {
        let mut hits = 0u64;
        for _ in 0..10_000 {
            if store_r.get(&0u64.to_le_bytes()).is_some() {
                hits += 1;
            }
        }
        hits
    });

    let store_w = store;
    let writer = thread::spawn(move || store_w.flush());

    let hits = reader.join().unwrap();
    writer.join().unwrap().expect("flush");

    assert_eq!(
        hits, 10_000,
        "reader saw {hits}/10_000 committed-seed hits during a concurrent flush"
    );
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion G — large values (> LMDB default page size of 4 KiB) trigger
// LMDB's overflow-page path. Confirm 1 MiB+ values round-trip.
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn large_value_round_trips() {
    let tmp = TempDir::new().unwrap();
    let store = BlobStore::open(tmp.path().join("blobs")).expect("open");

    let mut huge = fact(42, "huge.ts");
    // ~1 MiB of payload via a single very long path string.
    huge.path = "x".repeat(1_048_576);
    store.put(&huge);
    store.flush().expect("flush huge");

    let got = store.get(&42u64.to_le_bytes()).expect("hit");
    assert_eq!(got.path.len(), 1_048_576);
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion H — open() on a path that's a regular file. Must not panic.
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn open_on_regular_file_returns_none_gracefully() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("not-a-dir");
    std::fs::write(&path, b"i am a file, not a directory").unwrap();

    let result = BlobStore::open(path);
    assert!(
        result.is_none(),
        "opening on a regular file path must not panic and should return None"
    );
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion I — long-lived RoTxn during keys_not_in() must not block a
// concurrent writer AND must hold a stable snapshot (no torn reads).
// ───────────────────────────────────────────────────────────────────────────

const SNAPSHOT_STEP_TIMEOUT: Duration = Duration::from_secs(30);

#[test]
fn long_read_snapshot_isolated_from_concurrent_write() {
    let tmp = TempDir::new().unwrap();
    let store = Arc::new(BlobStore::open(tmp.path().join("blobs")).expect("open"));

    for i in 0..5_000u64 {
        store.put(&fact(i, "x.ts"));
    }
    store.flush().expect("flush");

    let (snapshot_open_tx, snapshot_open_rx) = mpsc::channel::<()>();
    let (write_committed_tx, write_committed_rx) = mpsc::channel::<()>();

    let store_r = store.clone();
    let reader = thread::spawn(move || {
        let keep: std::collections::HashSet<[u8; 8]> =
            (0..2_500u64).map(|i| i.to_le_bytes()).collect();
        store_r
            .keys_not_in_with_snapshot_hook(&keep, || {
                snapshot_open_tx.send(()).expect("announce open snapshot");
                write_committed_rx
                    .recv_timeout(SNAPSHOT_STEP_TIMEOUT)
                    .expect("writer must commit while the read snapshot is open");
            })
            .expect("keys_not_in")
    });

    let store_w = store;
    let writer = thread::spawn(move || {
        snapshot_open_rx
            .recv_timeout(SNAPSHOT_STEP_TIMEOUT)
            .expect("reader must open its snapshot");
        store_w.put(&fact(9_999_999, "late.ts"));
        store_w.flush().expect("late flush");
        write_committed_tx
            .send(())
            .expect("announce committed write");
    });

    let orphans = reader.join().unwrap();
    writer.join().unwrap();

    // The reader's snapshot must be from before the writer commit, so the
    // late key MUST NOT appear; the 2_500..5_000 orphans MUST all appear.
    assert!(
        !orphans.contains(&9_999_999u64.to_le_bytes()),
        "long-lived RoTxn must not see post-snapshot writes"
    );
    assert_eq!(
        orphans.len(),
        2_500,
        "reader saw {} orphans, expected 2_500",
        orphans.len()
    );
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion J — many flushes rewriting the same keys must not grow the
// file unboundedly (LMDB free-list reuse).
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn many_flushes_do_not_unboundedly_grow_file() {
    let tmp = TempDir::new().unwrap();
    let store = BlobStore::open(tmp.path().join("blobs")).expect("open");

    // 200 flushes × 50 keys, rewriting the same 50 keys each round.
    for round in 0..200u64 {
        for i in 0..50u64 {
            store.put(&fact(i, &format!("r{round}-i{i}.ts")));
        }
        store.flush().expect("flush");
    }

    let data_mdb = tmp.path().join("blobs").join("data.mdb");
    let apparent = std::fs::metadata(&data_mdb).map(|m| m.len()).unwrap_or(0);
    let on_disk = std::fs::metadata(&data_mdb)
        .ok()
        .map(|m| {
            use std::os::unix::fs::MetadataExt;
            m.blocks() * 512
        })
        .unwrap_or(apparent);

    eprintln!("after 200 flushes: apparent={apparent} bytes, blocks*512={on_disk} bytes");

    // The apparent file size is sparse-bounded to map_size; the meaningful
    // metric is the allocated-blocks count. 50 unique keys with ~150 B
    // postcard payload should occupy at most a few MiB even with churn.
    assert!(
        on_disk < 16 * 1024 * 1024,
        "on-disk size {on_disk} bytes exceeded 16 MiB after 200 flushes of 50 keys"
    );
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion F — the headline feature. Two PROCESSES sharing the env.
// ───────────────────────────────────────────────────────────────────────────

fn helper_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_blob_store_torture_helper"))
}

#[test]
fn two_processes_concurrent_open_does_not_deopt() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("blobs");
    let bin = helper_bin();

    let writer = std::process::Command::new(&bin)
        .arg("writer")
        .arg(&dir)
        .arg("0")
        .arg("5000")
        .spawn()
        .expect("spawn writer");

    let reader_status = std::process::Command::new(&bin)
        .arg("reader")
        .arg(&dir)
        .arg("0")
        .arg("0")
        .status()
        .expect("spawn reader");

    let writer_status = writer.wait_with_output().expect("writer wait");

    assert!(
        reader_status.success(),
        "reader open failed while writer was active (regression to redb DatabaseAlreadyOpen)"
    );
    assert!(
        writer_status.status.success(),
        "writer failed: stderr={:?}",
        String::from_utf8_lossy(&writer_status.stderr)
    );

    let after = std::process::Command::new(&bin)
        .arg("reader")
        .arg(&dir)
        .arg("0")
        .arg("5000")
        .status()
        .expect("spawn reader2");
    assert!(after.success(), "post-writer reader must see all 5000 keys");
}

#[test]
fn two_writer_processes_serialize_and_both_persist() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("blobs");
    let bin = helper_bin();

    let w1 = std::process::Command::new(&bin)
        .arg("writer")
        .arg(&dir)
        .arg("0")
        .arg("2000")
        .spawn()
        .expect("w1");
    let w2 = std::process::Command::new(&bin)
        .arg("writer")
        .arg(&dir)
        .arg("2000")
        .arg("2000")
        .spawn()
        .expect("w2");

    let r1 = w1.wait_with_output().expect("w1 wait");
    let r2 = w2.wait_with_output().expect("w2 wait");
    assert!(
        r1.status.success(),
        "w1 failed: stderr={:?}",
        String::from_utf8_lossy(&r1.stderr)
    );
    assert!(
        r2.status.success(),
        "w2 failed: stderr={:?}",
        String::from_utf8_lossy(&r2.stderr)
    );

    let reader = std::process::Command::new(&bin)
        .arg("reader")
        .arg(&dir)
        .arg("0")
        .arg("4000")
        .status()
        .expect("spawn reader");
    assert!(
        reader.success(),
        "both writers' entries must be visible after both processes complete"
    );
}

#[test]
fn eight_concurrent_processes_mixed_readers_and_writers() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("blobs");
    let bin = helper_bin();

    // 4 writers (each writes a disjoint 500-key range) + 4 readers that
    // try to open the env at the same time. The point isn't to verify
    // ordering (impossible without synchronization) — it's to verify
    // every process completes without lock-out and the final state is
    // consistent.
    let mut writers = Vec::new();
    for w in 0..4u64 {
        writers.push(
            std::process::Command::new(&bin)
                .arg("writer")
                .arg(&dir)
                .arg((w * 500).to_string())
                .arg("500")
                .spawn()
                .expect("spawn writer"),
        );
    }
    let mut readers = Vec::new();
    for _ in 0..4 {
        readers.push(
            std::process::Command::new(&bin)
                .arg("reader")
                .arg(&dir)
                .arg("0")
                .arg("0") // empty range; only validates open succeeds
                .spawn()
                .expect("spawn reader"),
        );
    }

    for (i, w) in writers.into_iter().enumerate() {
        let r = w.wait_with_output().expect("writer wait");
        assert!(
            r.status.success(),
            "writer {i} failed: stderr={:?}",
            String::from_utf8_lossy(&r.stderr)
        );
    }
    for (i, r) in readers.into_iter().enumerate() {
        let out = r.wait_with_output().expect("reader wait");
        assert!(
            out.status.success(),
            "reader {i} failed: stderr={:?}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let final_reader = std::process::Command::new(&bin)
        .arg("reader")
        .arg(&dir)
        .arg("0")
        .arg("2000")
        .status()
        .expect("spawn final reader");
    assert!(
        final_reader.success(),
        "after 4 writers each wrote 500 disjoint keys, all 2000 must be visible"
    );
}

// ───────────────────────────────────────────────────────────────────────────
// Suspicion E′ — application-level impact of the in-process duplicate-open
// rule. Document the failure shape so callers know what to expect.
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn second_open_while_first_alive_returns_none_within_same_process() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("blobs");
    let first = BlobStore::open(path.clone()).expect("first open");
    let _ = &first;
    first.put(&fact(1, "a.ts"));
    first.flush().expect("flush");

    // While `first` is still alive, a second open returns None. Callers
    // (today: GitCache::open via the `?` operator) propagate that as
    // "no cache available" and fall back to cold rebuild.
    let second = BlobStore::open(path);
    assert!(
        second.is_none(),
        "second BlobStore::open() in same process while first is alive \
         must return None; if this changes, GitCache callers may need updating"
    );
    drop(first);
}

// ───────────────────────────────────────────────────────────────────────────
// Fix for Finding 1: flush() must preserve `pending` on failure so a
// subsequent retry can recover the data. We force a deterministic
// failure by opening with a tiny map_size and writing enough to
// overflow it.
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn flush_failure_preserves_pending_for_retry() {
    let tmp = TempDir::new().unwrap();

    // Tiny map (64 KiB) so we can overflow it deterministically.
    let store =
        BlobStore::open_with_map_size(tmp.path().join("blobs"), 64 * 1024).expect("open small");

    // Stage enough data to overflow the map on commit. Each fact is
    // small (~150 B postcard); 4_000 of them is ~600 KiB ≫ 64 KiB.
    for i in 0..4_000u64 {
        store.put(&fact(i, "x.ts"));
    }

    let before = store.pending_len();
    assert_eq!(
        before, 4_000,
        "pending must hold 4_000 entries before flush"
    );

    let first_attempt = store.flush();
    assert!(
        first_attempt.is_err(),
        "flush into a 64 KiB map with ~600 KiB pending must fail"
    );
    eprintln!("first flush err: {first_attempt:?}");

    // Fix #1: after a failed flush, the buffered entries must still be
    // present in `pending` so a caller can retry (or persist them out
    // of band). Without this, a transient commit failure silently drops
    // a build's worth of fact deltas.
    let after = store.pending_len();
    assert_eq!(
        after, before,
        "after a failed flush, pending must still hold every entry; \
         had {before} before, now has {after}"
    );

    // Add one more entry and re-flush; it must still fail (map is still
    // too small) but pending must now hold 4_001 — proving the old
    // batch was put back rather than left over from before.
    store.put(&fact(99_999_999, "plus-one.ts"));
    let second_attempt = store.flush();
    assert!(second_attempt.is_err(), "second flush must also fail");
    assert_eq!(
        store.pending_len(),
        4_001,
        "after a second failed flush with one extra put, pending must hold 4_001 \
         (proves entries are being put back, not just persisting from before)"
    );
}
