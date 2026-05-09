//! Tests for the PID-aware advisory compaction lock.
//!
//! These tests verify:
//! - Lock acquisition creates lockfile with PID
//! - Concurrent acquires honor mutual exclusion
//! - Lockfile cleanup on drop
//! - Correct PID reporting for held locks

#![cfg(unix)]

use std::fs;
use std::sync::{Arc, Barrier};
use std::thread;
use tempfile::TempDir;

use soll_store::segment::lock::{try_acquire, LockOutcome};

#[test]
fn acquire_creates_lockfile_with_pid() {
    let tmp = TempDir::new().unwrap();
    let lock_path = tmp.path().join(".compact.lock");

    let outcome = try_acquire(&lock_path).unwrap();
    match outcome {
        LockOutcome::Acquired(_guard) => {
            // Lockfile should exist
            assert!(lock_path.exists());

            // Read the file and verify it contains our PID
            let contents = fs::read_to_string(&lock_path).unwrap();
            let written_pid: u32 = contents.trim().parse().unwrap();
            assert_eq!(written_pid, std::process::id());
        }
        LockOutcome::HeldByLive(_) => panic!("Expected Acquired on first try"),
    }
}

#[test]
fn concurrent_acquires_one_wins_others_held_by_live() {
    let tmp = TempDir::new().unwrap();
    let lock_path = Arc::new(tmp.path().join(".compact.lock"));
    let barrier = Arc::new(Barrier::new(4));

    // Spawn 4 threads that all try to acquire simultaneously
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let lock_path = Arc::clone(&lock_path);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                try_acquire(&lock_path).unwrap()
            })
        })
        .collect();

    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();

    // Count acquired vs held
    let acquired_count = results
        .iter()
        .filter(|r| matches!(r, LockOutcome::Acquired(_)))
        .count();
    let held_count = results
        .iter()
        .filter(|r| matches!(r, LockOutcome::HeldByLive(_)))
        .count();

    assert_eq!(
        acquired_count, 1,
        "Exactly one thread should acquire the lock"
    );
    assert_eq!(held_count, 3, "Three threads should see HeldByLive");

    // Drop the winner (guard goes out of scope in results drop)
    drop(results);

    // Now acquiring should succeed
    match try_acquire(&lock_path).unwrap() {
        LockOutcome::Acquired(_) => {}
        LockOutcome::HeldByLive(_) => panic!("Lock should be free after drop"),
    }
}

#[test]
fn lockfile_removed_on_drop() {
    let tmp = TempDir::new().unwrap();
    let lock_path = tmp.path().join(".compact.lock");

    {
        let outcome = try_acquire(&lock_path).unwrap();
        match outcome {
            LockOutcome::Acquired(_guard) => {
                assert!(lock_path.exists(), "Lockfile should exist while held");
                // Guard drops at end of scope
            }
            LockOutcome::HeldByLive(_) => panic!("Expected Acquired on first try"),
        }
    }

    // After guard drops, lockfile should be removed
    assert!(!lock_path.exists(), "Lockfile should be removed after drop");
}

#[test]
fn held_by_live_returns_correct_pid() {
    let tmp = TempDir::new().unwrap();
    let lock_path = Arc::new(tmp.path().join(".compact.lock"));

    // Thread A acquires the lock
    let lock_path_a = Arc::clone(&lock_path);
    let (tx, rx) = std::sync::mpsc::channel();

    let holder = thread::spawn(move || {
        let outcome = try_acquire(&lock_path_a).unwrap();
        match outcome {
            LockOutcome::Acquired(guard) => {
                tx.send(()).unwrap(); // Signal we have the lock
                thread::sleep(std::time::Duration::from_millis(100));
                guard // Keep guard alive until thread ends
            }
            LockOutcome::HeldByLive(_) => panic!("Expected Acquired in holder thread"),
        }
    });

    // Wait for holder to acquire
    rx.recv().unwrap();

    // Thread B tries to acquire
    let outcome = try_acquire(&lock_path).unwrap();
    match outcome {
        LockOutcome::HeldByLive(pid) => {
            assert_eq!(pid, std::process::id(), "Should report our own PID");
        }
        LockOutcome::Acquired(_) => panic!("Should not acquire while holder has lock"),
    }

    holder.join().unwrap();
}
