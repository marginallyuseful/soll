//! Content-addressed blob store backed by LMDB (via `heed`).
//!
//! [`BlobStore`] is the on-disk implementation of the [`BlobCache`] trait
//! used by [`GitCache`](crate::git_cache::GitCache). It stores
//! [`CachedFileFact`] entries keyed by their 8-byte content hash inside
//! an LMDB environment. Writes are buffered in memory and committed in a
//! single transaction on [`flush`](BlobCache::flush).
//!
//! # Why LMDB
//!
//! The previous implementation used redb, which acquires a process-exclusive
//! `flock` on `Database::open` for both reads and writes. Two concurrent
//! `soll` processes (a CI matrix, a watcher running alongside a CLI
//! invocation, parallel `soll_inspect` tool calls in pi) hit
//! `DatabaseAlreadyOpen` and silently fell through to "no cache", forcing
//! a full cold reparse.
//!
//! LMDB's locking model is N concurrent readers + 1 concurrent writer
//! across processes, coordinated by a shared reader table mmap'd into
//! `lock.mdb`. This is the property that makes the cache safe to share
//! across simultaneous `soll` invocations.
//!
//! # Concurrency posture
//!
//! - Reads open and close an `RoTxn` per call. Holding a reader across a
//!   write would pin LMDB's free list and cause unbounded file growth in
//!   long-lived processes — short txns are mandatory in the hot path.
//! - Writes buffer in `pending` and commit in a single `RwTxn` from
//!   [`flush`](BlobCache::flush). The writer briefly serializes other
//!   writers but never blocks readers.
//! - `map_size` is set generously (16 GiB on 64-bit). LMDB files are
//!   sparse to `map_size` on Linux/ext4, macOS/APFS, btrfs and XFS, so
//!   this is an address-space reservation rather than an upfront disk
//!   allocation.
//!
//! # Directory layout
//!
//! [`BlobStore::open`] creates `dir/data.mdb` and `dir/lock.mdb`. The
//! caller passes a directory path (typically `.git/soll/blobs/`), not a
//! file path. This is a deliberate API shape change from the previous
//! redb-backed store, which keyed off a single file path.

use std::path::PathBuf;
use std::sync::Mutex;

use heed::types::Bytes;
use heed::{Database, Env, EnvOpenOptions};

use crate::traits::BlobCache;
use crate::types::CachedFileFact;

/// Default LMDB address-space reservation (16 GiB).
///
/// The on-disk file is sparse to this size on supported filesystems, so
/// the reservation does not consume disk until written to. Chosen large
/// enough that no realistic soll cache will ever hit `MDB_MAP_FULL`.
const DEFAULT_MAP_SIZE: usize = 16 * 1024 * 1024 * 1024;

/// LMDB named-database key for the content-addressed facts table.
const BLOBS_DB: &str = "blobs";

/// Content-addressed blob store backed by an LMDB environment.
///
/// Each entry is a [`CachedFileFact`] stored under its 8-byte content
/// hash. Multiple processes may open the same store and read concurrently;
/// writers serialize across processes but never block readers (LMDB MVCC).
pub struct BlobStore {
    /// Filesystem directory holding the LMDB env (`data.mdb`, `lock.mdb`).
    ///
    /// Retained for logging and diagnostic purposes.
    #[allow(dead_code)]
    dir: PathBuf,
    /// The open LMDB env. One per `BlobStore` instance.
    env: Env,
    /// The single named database (`"blobs"`) inside the env.
    db: Database<Bytes, Bytes>,
    /// In-memory write buffer: `(content_hash, postcard_bytes)` pairs queued
    /// since the last `flush`. Protected by a `Mutex` to allow `put` from
    /// multiple rayon threads.
    pending: Mutex<Vec<([u8; 8], Vec<u8>)>>,
}

impl BlobStore {
    /// Return all keys in the blob store that are NOT present in `keep`.
    ///
    /// Opens a short read transaction and iterates every entry in the
    /// `blobs` table. Any key whose 8-byte content hash is absent from
    /// `keep` is collected into the returned `Vec`. Use this to find
    /// unreferenced blobs before a GC sweep.
    ///
    /// # Errors
    ///
    /// Returns an error string if the read transaction or iteration fails.
    pub fn keys_not_in(
        &self,
        keep: &std::collections::HashSet<[u8; 8]>,
    ) -> Result<Vec<[u8; 8]>, String> {
        self.keys_not_in_with_snapshot_hook(keep, || {})
    }

    /// Same as [`keys_not_in`](Self::keys_not_in), and calls `after_snapshot`
    /// once the read transaction is open, before the first entry is read.
    ///
    /// Tests use the hook to order a concurrent write after the snapshot
    /// starts. Production code has no reason to call this method.
    ///
    /// # Errors
    ///
    /// Returns an error string if the read transaction or iteration fails.
    #[doc(hidden)]
    pub fn keys_not_in_with_snapshot_hook(
        &self,
        keep: &std::collections::HashSet<[u8; 8]>,
        after_snapshot: impl FnOnce(),
    ) -> Result<Vec<[u8; 8]>, String> {
        let rtxn = self
            .env
            .read_txn()
            .map_err(|e| format!("begin read: {e}"))?;
        after_snapshot();
        let mut orphans = Vec::new();
        for entry in self.db.iter(&rtxn).map_err(|e| format!("iter: {e}"))? {
            let (k, _v) = entry.map_err(|e| format!("entry: {e}"))?;
            if k.len() == 8 {
                let mut arr = [0u8; 8];
                arr.copy_from_slice(k);
                if !keep.contains(&arr) {
                    orphans.push(arr);
                }
            }
        }
        Ok(orphans)
    }

    /// Delete blobs identified by their 8-byte content hashes.
    ///
    /// Opens a single write transaction, removes every key in `keys` from
    /// the `blobs` table, and commits. Keys that do not exist are silently
    /// skipped (LMDB's `delete` returns `false` rather than erroring).
    ///
    /// # Errors
    ///
    /// Returns an error string if the transaction or commit fails.
    pub fn delete_keys(&self, keys: &[[u8; 8]]) -> Result<(), String> {
        if keys.is_empty() {
            return Ok(());
        }
        let mut wtxn = self
            .env
            .write_txn()
            .map_err(|e| format!("begin write: {e}"))?;
        for key in keys {
            self.db
                .delete(&mut wtxn, key.as_slice())
                .map_err(|e| format!("delete: {e}"))?;
        }
        wtxn.commit().map_err(|e| format!("commit: {e}"))?;
        Ok(())
    }

    /// Count the number of blobs currently stored.
    ///
    /// Opens a short read transaction and returns the entry count of the
    /// `blobs` database. Useful for diagnostic output and post-GC
    /// verification in tests.
    ///
    /// # Errors
    ///
    /// Returns an error string if the read transaction or count fails.
    pub fn count(&self) -> Result<usize, String> {
        let rtxn = self
            .env
            .read_txn()
            .map_err(|e| format!("begin read: {e}"))?;
        let len = self.db.len(&rtxn).map_err(|e| format!("len: {e}"))?;
        Ok(len as usize)
    }

    /// Open (or create) an LMDB-backed blob store at `dir` using the
    /// default 16 GiB map size.
    ///
    /// `dir` is the directory that will hold the LMDB env files
    /// (`data.mdb`, `lock.mdb`). Created if it does not exist. Returns
    /// `None` if env creation, database open, or the initialising
    /// transaction fails.
    pub fn open(dir: PathBuf) -> Option<Self> {
        Self::open_with_map_size(dir, DEFAULT_MAP_SIZE)
    }

    /// Open (or create) an LMDB-backed blob store at `dir` with a
    /// caller-supplied address-space reservation.
    ///
    /// `map_size` is the maximum total size of the env (sparse to that
    /// size on supported filesystems). Almost all callers should use
    /// [`open`](Self::open); this entry point exists for environments
    /// with constrained disk address space (e.g. NFS where the file is
    /// not properly sparse) and for tests that need to provoke
    /// `MDB_MAP_FULL` deterministically.
    ///
    /// Returns `None` if env creation, database open, or the initialising
    /// transaction fails.
    pub fn open_with_map_size(dir: PathBuf, map_size: usize) -> Option<Self> {
        std::fs::create_dir_all(&dir).ok()?;
        // SAFETY: LMDB envs use mmap. The caller guarantees `dir` is a
        // regular directory on a local filesystem; soll never forks after
        // env open, and we hold exactly one env per process per path
        // (`GitCache::open` is called once per soll invocation).
        let env = unsafe {
            EnvOpenOptions::new()
                .map_size(map_size)
                .max_dbs(2)
                .open(&dir)
                .ok()?
        };
        let mut wtxn = env.write_txn().ok()?;
        let db: Database<Bytes, Bytes> = env.create_database(&mut wtxn, Some(BLOBS_DB)).ok()?;
        wtxn.commit().ok()?;
        Some(Self {
            dir,
            env,
            db,
            pending: Mutex::new(Vec::new()),
        })
    }

    /// Number of entries currently buffered in `pending` (i.e. `put` but
    /// not yet successfully flushed).
    ///
    /// Exposed primarily for tests that need to verify the
    /// [`flush`](BlobCache::flush) failure-recovery contract: if a
    /// flush returns `Err`, the entries it attempted to write remain in
    /// `pending` and a subsequent successful flush will persist them.
    pub fn pending_len(&self) -> usize {
        self.pending.lock().unwrap().len()
    }
}

impl BlobCache for BlobStore {
    /// Look up a fact by its 8-byte content hash.
    ///
    /// Opens a short read transaction. Returns `None` on any error
    /// (missing key, deserialisation failure, or transaction error).
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact> {
        let rtxn = self.env.read_txn().ok()?;
        let bytes = self.db.get(&rtxn, content_hash.as_slice()).ok()??;
        postcard::from_bytes(bytes).ok()
    }

    /// Serialise `fact` with postcard and push it onto the pending write
    /// buffer.
    ///
    /// If serialisation fails the entry is silently dropped — callers
    /// that need durability guarantees should check `flush` for errors.
    fn put(&self, fact: &CachedFileFact) {
        if let Ok(bytes) = postcard::to_allocvec(fact) {
            self.pending
                .lock()
                .unwrap()
                .push((fact.content_hash, bytes));
        }
    }

    /// Commit all pending entries to LMDB in a single write transaction.
    ///
    /// After a successful flush the write buffer is empty. If the buffer
    /// was already empty this is a no-op and returns `Ok(())` immediately.
    ///
    /// # Recovery on failure
    ///
    /// If the write transaction or its commit fails, the entries this
    /// call attempted to write are placed back into `pending` so a
    /// subsequent successful flush can persist them. Because values are
    /// content-addressed (the key is a hash of the value), interleaving
    /// with concurrent `put` calls during the failure window is safe:
    /// duplicates collapse to the same byte-identical entry on retry.
    fn flush(&self) -> Result<(), String> {
        // Take the current pending batch under the lock. A failed flush
        // restores it; a successful flush leaves the buffer empty.
        let entries: Vec<([u8; 8], Vec<u8>)> = std::mem::take(&mut *self.pending.lock().unwrap());
        if entries.is_empty() {
            return Ok(());
        }

        // Wrap the txn lifecycle so we can put the batch back on any
        // failure path — begin_write, per-entry put, or final commit.
        let result = (|| -> Result<(), String> {
            let mut wtxn = self
                .env
                .write_txn()
                .map_err(|e| format!("begin write: {e}"))?;
            for (hash, data) in &entries {
                self.db
                    .put(&mut wtxn, hash.as_slice(), data.as_slice())
                    .map_err(|e| format!("put: {e}"))?;
            }
            wtxn.commit().map_err(|e| format!("commit: {e}"))?;
            Ok(())
        })();

        if let Err(e) = result {
            // Restore the batch to `pending` so a retry can recover.
            // Order doesn't matter — keys are content-hashes and values
            // are byte-identical for the same key.
            self.pending.lock().unwrap().extend(entries);
            return Err(e);
        }
        Ok(())
    }
}
