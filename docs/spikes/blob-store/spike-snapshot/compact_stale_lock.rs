//! Scenario: a previous process left a `.compact.lock` with its PID, then died.
//! Expected: a fresh process takes the lock anyway via liveness probe.

use soll_blob_spike::compactor::compact_with_lock;
use soll_blob_spike::SegmentStore;

fn key(s: u32) -> [u8; 8] { xxhash_rust::xxh3::xxh3_64(&s.to_le_bytes()).to_le_bytes() }
fn payload(s: u32) -> Vec<u8> { format!("v{s}").into_bytes() }

fn main_test() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("store");

    // Seed.
    let store = SegmentStore::open(&path).unwrap();
    for seg in 0u32..5 {
        for e in 0u32..100 { store.put(key(seg * 100 + e), payload(seg * 100 + e)); }
        store.flush().unwrap();
        std::thread::sleep(std::time::Duration::from_micros(1));
    }
    drop(store);

    let lock_path = path.join("packs").join(".compact.lock");

    // Simulate a dead-PID lockfile by writing an unlikely-to-be-live PID
    // (PID 999999 is well above default kernel pid_max on macOS) without
    // actually holding flock. The acquisition path will see "no flock
    // contention", succeed, overwrite — but that's not testing the recovery
    // path. To test recovery, we need the file to be flock-held when we
    // arrive. We do this by spawning a child that holds the flock, then
    // killing it.

    use std::process::{Command, Stdio};
    let me = std::env::current_exe().unwrap();
    let mut child = Command::new(&me)
        .args(["holder", path.to_str().unwrap()])
        .stdout(Stdio::piped()).stderr(Stdio::inherit())
        .spawn().expect("spawn holder");

    // Wait for child to acknowledge it holds the lock.
    use std::io::{BufRead, BufReader};
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let line = lines.next().expect("holder output").expect("holder output");
    eprintln!("[parent] holder said: {line}");
    assert!(line.contains("HELD"), "holder did not hold lock");

    // SIGKILL the child. This DOES release the flock (kernel cleans up fd on
    // process death), but the lockfile on disk is left intact with the dead PID.
    use std::os::unix::process::ExitStatusExt;
    unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGKILL) };
    let status = child.wait().expect("wait holder");
    eprintln!("[parent] holder killed: {status:?} (signal={:?})", status.signal());

    assert!(lock_path.exists(), "expected .compact.lock to remain on disk");

    // After SIGKILL, flock is released (so the lock is takable), but the file
    // contents still record a dead PID. Let's verify the takeover works.
    let drop = std::collections::HashSet::new();
    let outcome = compact_with_lock(&path, &drop).expect("compact_with_lock");
    match outcome {
        Some(p) => eprintln!("[parent] reclaimed dead lock and compacted -> {}", p.display()),
        None => panic!("[parent] compactor BAILED — recovery from dead PID failed"),
    }

    // Verify integrity.
    let store = SegmentStore::open(&path).unwrap();
    for s in 0u32..500 {
        let got = store.get(&key(s));
        assert_eq!(got.as_deref(), Some(&payload(s)[..]), "missing/garbled at {s}");
    }
    let segs = std::fs::read_dir(path.join("packs")).unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().map(|x| x == "seg").unwrap_or(false)).count();
    println!("[parent] final segment count: {segs}, all 500 keys readable");
    println!("[parent] OK");
}

fn run_holder() {
    use soll_blob_spike::compactor::{try_acquire, LockOutcome};
    let path = std::path::PathBuf::from(std::env::args().nth(2).unwrap());
    let lock_path = path.join("packs").join(".compact.lock");
    std::fs::create_dir_all(lock_path.parent().unwrap()).unwrap();
    let _g = match try_acquire(&lock_path).expect("acquire") {
        LockOutcome::Acquired(g) => g,
        LockOutcome::HeldByLive(p) => panic!("holder couldn't acquire, held by {p}"),
    };
    println!("HELD pid={}", std::process::id());
    use std::io::Write;
    std::io::stdout().flush().unwrap();
    // Sleep forever; parent will SIGKILL us.
    std::thread::sleep(std::time::Duration::from_secs(60));
    drop(_g);
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("holder") {
        run_holder();
    } else {
        main_test();
    }
}
