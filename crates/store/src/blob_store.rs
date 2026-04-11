//! Content-addressed blob store backed by redb.
//!
//! `RedbBlobStore` is the on-disk implementation of the `BlobCache` trait. It
//! stores `CachedFileFact` entries keyed by their 8-byte content hash inside a
//! redb embedded database. Writes are buffered in memory and committed in a
//! single transaction on `flush`.

use std::path::PathBuf;
use std::sync::Mutex;

use redb::{Database, ReadableTable, ReadableTableMetadata, TableDefinition};

use crate::traits::BlobCache;
use crate::types::CachedFileFact;

/// The redb table definition used to store facts.
///
/// Keys are 8-byte content hashes (stored as byte slices). Values are
/// postcard-serialized `CachedFileFact` bytes.
const FACTS_TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("facts");

/// Content-addressed blob store backed by a redb database file.
///
/// Each entry is a `CachedFileFact` stored under its 8-byte content hash.
/// Concurrent reads are supported because redb allows multiple simultaneous
/// read transactions. Writes accumulate in `pending` and are committed
/// atomically by `flush`.
pub struct RedbBlobStore {
    /// Filesystem path of the redb database file.
    ///
    /// Retained so callers can inspect or log the backing file location.
    #[allow(dead_code)]
    path: PathBuf,
    /// The open redb database handle.
    db: Database,
    /// In-memory write buffer: `(content_hash, postcard_bytes)` pairs queued
    /// since the last `flush`. Protected by a `Mutex` to allow `put` from
    /// multiple rayon threads.
    pending: Mutex<Vec<([u8; 8], Vec<u8>)>>,
}

impl RedbBlobStore {
    /// Open (or create) a redb blob store at `path`.
    ///
    /// Creates the `facts` table if it does not already exist. Returns `None`
    /// if the database cannot be opened or the table cannot be initialised.
    pub fn open(path: PathBuf) -> Option<Self> {
        let db = Database::create(&path).ok()?;
        // Ensure the facts table exists before any reads/writes.
        let write_txn = db.begin_write().ok()?;
        write_txn.open_table(FACTS_TABLE).ok()?;
        write_txn.commit().ok()?;
        Some(RedbBlobStore {
            path,
            db,
            pending: Mutex::new(Vec::new()),
        })
    }
}

impl RedbBlobStore {
    /// Return all keys in the blob store that are NOT present in `keep`.
    ///
    /// Opens a read transaction and iterates every entry in the `facts` table.
    /// Any key whose 8-byte content hash is absent from `keep` is collected into
    /// the returned `Vec`. Use this to find unreferenced blobs before a GC sweep.
    ///
    /// # Errors
    ///
    /// Returns an error string if the read transaction or table open fails.
    pub fn keys_not_in(
        &self,
        keep: &std::collections::HashSet<[u8; 8]>,
    ) -> Result<Vec<[u8; 8]>, String> {
        let read_txn = self
            .db
            .begin_read()
            .map_err(|e| format!("begin read: {e}"))?;
        let table = read_txn
            .open_table(FACTS_TABLE)
            .map_err(|e| format!("open table: {e}"))?;
        let mut orphans = Vec::new();
        for entry in table.iter().map_err(|e| format!("iter: {e}"))? {
            let (k, _) = entry.map_err(|e| format!("entry: {e}"))?;
            let key_bytes: &[u8] = k.value();
            if key_bytes.len() == 8 {
                let mut arr = [0u8; 8];
                arr.copy_from_slice(key_bytes);
                if !keep.contains(&arr) {
                    orphans.push(arr);
                }
            }
        }
        Ok(orphans)
    }

    /// Delete blobs identified by their 8-byte content hashes.
    ///
    /// Opens a single write transaction, removes every key in `keys` from the
    /// `facts` table, and commits. Keys that do not exist are silently skipped.
    ///
    /// # Errors
    ///
    /// Returns an error string if the transaction, table open, or commit fails.
    pub fn delete_keys(&self, keys: &[[u8; 8]]) -> Result<(), String> {
        if keys.is_empty() {
            return Ok(());
        }
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| format!("begin write: {e}"))?;
        {
            let mut table = write_txn
                .open_table(FACTS_TABLE)
                .map_err(|e| format!("open table: {e}"))?;
            for key in keys {
                table
                    .remove(key.as_slice())
                    .map_err(|e| format!("remove: {e}"))?;
            }
        }
        write_txn.commit().map_err(|e| format!("commit: {e}"))?;
        Ok(())
    }

    /// Count the number of blobs currently stored.
    ///
    /// Opens a read transaction and returns `table.len()` as a `usize`. Useful
    /// for diagnostic output and post-GC verification in tests.
    ///
    /// # Errors
    ///
    /// Returns an error string if the read transaction or table open fails.
    pub fn count(&self) -> Result<usize, String> {
        let read_txn = self
            .db
            .begin_read()
            .map_err(|e| format!("begin read: {e}"))?;
        let table = read_txn
            .open_table(FACTS_TABLE)
            .map_err(|e| format!("open table: {e}"))?;
        let len = table.len().map_err(|e| format!("len: {e}"))?;
        Ok(len as usize)
    }
}

impl BlobCache for RedbBlobStore {
    /// Look up a fact by its 8-byte content hash.
    ///
    /// Opens a read transaction, looks up the hash, and deserialises the
    /// stored postcard bytes. Returns `None` on any error (missing key,
    /// deserialisation failure, or transaction error).
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact> {
        let read_txn = self.db.begin_read().ok()?;
        let table = read_txn.open_table(FACTS_TABLE).ok()?;
        let value = table.get(content_hash.as_slice()).ok()??;
        postcard::from_bytes(value.value()).ok()
    }

    /// Serialise `fact` with postcard and push it onto the pending write buffer.
    ///
    /// If serialisation fails the entry is silently dropped — callers that need
    /// durability guarantees should check `flush` for errors.
    fn put(&self, fact: &CachedFileFact) {
        if let Ok(bytes) = postcard::to_allocvec(fact) {
            self.pending
                .lock()
                .unwrap()
                .push((fact.content_hash, bytes));
        }
    }

    /// Commit all pending entries to redb in a single write transaction.
    ///
    /// After a successful flush the write buffer is empty. If the buffer was
    /// already empty this is a no-op and returns `Ok(())` immediately.
    fn flush(&self) -> Result<(), String> {
        let entries: Vec<([u8; 8], Vec<u8>)> = std::mem::take(&mut *self.pending.lock().unwrap());
        if entries.is_empty() {
            return Ok(());
        }
        let write_txn = self
            .db
            .begin_write()
            .map_err(|e| format!("begin write: {e}"))?;
        {
            let mut table = write_txn
                .open_table(FACTS_TABLE)
                .map_err(|e| format!("open table: {e}"))?;
            for (hash, data) in &entries {
                table
                    .insert(hash.as_slice(), data.as_slice())
                    .map_err(|e| format!("insert: {e}"))?;
            }
        }
        write_txn.commit().map_err(|e| format!("commit: {e}"))?;
        Ok(())
    }
}
