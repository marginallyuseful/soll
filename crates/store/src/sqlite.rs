//! SQLite-backed implementation of `FactsCache` with in-memory preload.
//!
//! `SqliteFactsCache` opens a SQLite database in WAL mode at construction time,
//! preloads every cached row into an in-memory `HashMap`, and serves all reads
//! from memory. Writes are buffered in a `pending` vector and flushed to disk
//! in a single transaction when `flush` is called.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, RwLock};

use rusqlite::Connection;

use crate::traits::FactsCache;
use crate::types::CachedFileFact;

/// A single in-memory cache entry holding raw postcard bytes alongside the
/// content hash for fast hash-only comparisons without deserialization.
struct CacheEntry {
    /// The 8-byte content hash stored alongside the fact.
    hash: [u8; 8],
    /// Postcard-serialized `CachedFileFact` bytes, deserialized lazily on read.
    data: Vec<u8>,
}

/// A SQLite-backed facts cache that preloads all rows into memory at open time.
///
/// This backend is designed for the common case where the cache fits comfortably
/// in memory (tens of thousands of files). SQLite with WAL mode provides crash
/// safety and concurrent-reader support, while the in-memory `HashMap` ensures
/// that read-heavy pipeline phases pay no I/O cost.
///
/// # Usage
///
/// ```no_run
/// use filescope_store::sqlite::SqliteFactsCache;
///
/// let cache = SqliteFactsCache::open(
///     std::path::Path::new("/tmp/cache.db"),
///     "1",
/// ).expect("failed to open cache");
/// ```
pub struct SqliteFactsCache {
    /// In-memory snapshot of all cached entries, keyed by workspace-relative path.
    /// Populated at open time and updated during `flush`.
    entries: RwLock<HashMap<String, CacheEntry>>,
    /// Buffered writes waiting to be persisted on the next `flush` call.
    pending: Mutex<Vec<CachedFileFact>>,
    /// SQLite connection, only acquired during `flush` and `open`.
    conn: Mutex<Connection>,
    /// The git HEAD revision stored in `cache_meta`, read at open time.
    revision: RwLock<Option<String>>,
}

impl SqliteFactsCache {
    /// Open (or create) a SQLite facts cache at the given path.
    ///
    /// On open this method:
    /// 1. Creates the parent directory if it does not exist.
    /// 2. Opens the SQLite database and enables WAL journal mode.
    /// 3. Creates the `facts_cache` and `cache_meta` tables if they do not exist.
    /// 4. Checks the stored `schema_version`; if it differs from `schema_version`,
    ///    all cached facts are deleted and the version is updated.
    /// 5. Reads the stored `head_rev` into memory.
    /// 6. Preloads every row from `facts_cache` into an in-memory `HashMap`.
    ///
    /// Returns an error string if any SQLite operation fails.
    pub fn open(db_path: &Path, schema_version: &str) -> Result<Self, String> {
        // 1. Ensure parent directory exists.
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create parent directory: {e}"))?;
        }

        // 2. Open connection and enable WAL.
        let conn =
            Connection::open(db_path).map_err(|e| format!("failed to open sqlite db: {e}"))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA mmap_size=1073741824;")
            .map_err(|e| format!("failed to set pragmas: {e}"))?;

        // 3. Create tables.
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS facts_cache (
                path TEXT PRIMARY KEY NOT NULL,
                hash BLOB NOT NULL,
                data BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS cache_meta (
                key TEXT PRIMARY KEY NOT NULL,
                value TEXT NOT NULL
            );",
        )
        .map_err(|e| format!("failed to create tables: {e}"))?;

        // 4. Check schema version; clear cache on mismatch.
        let stored_version: Option<String> = conn
            .query_row(
                "SELECT value FROM cache_meta WHERE key = 'schema_version'",
                [],
                |row| row.get(0),
            )
            .ok();

        if stored_version.as_deref() != Some(schema_version) {
            conn.execute("DELETE FROM facts_cache", [])
                .map_err(|e| format!("failed to clear facts_cache: {e}"))?;
            conn.execute(
                "INSERT OR REPLACE INTO cache_meta (key, value) VALUES ('schema_version', ?1)",
                [schema_version],
            )
            .map_err(|e| format!("failed to update schema_version: {e}"))?;
        }

        // 5. Read stored head_rev.
        let revision: Option<String> = conn
            .query_row(
                "SELECT value FROM cache_meta WHERE key = 'head_rev'",
                [],
                |row| row.get(0),
            )
            .ok();

        // 6. Preload all rows into memory.
        let row_count: usize = conn
            .query_row("SELECT count(*) FROM facts_cache", [], |r| r.get(0))
            .unwrap_or(0);
        let mut entries = HashMap::with_capacity(row_count);
        {
            let mut stmt = conn
                .prepare("SELECT path, hash, data FROM facts_cache")
                .map_err(|e| format!("failed to prepare preload query: {e}"))?;
            let rows = stmt
                .query_map([], |row| {
                    let path: String = row.get(0)?;
                    let hash_blob: Vec<u8> = row.get(1)?;
                    let data: Vec<u8> = row.get(2)?;
                    Ok((path, hash_blob, data))
                })
                .map_err(|e| format!("failed to execute preload query: {e}"))?;

            for row in rows {
                let (path, hash_blob, data) =
                    row.map_err(|e| format!("failed to read row: {e}"))?;
                let mut hash = [0u8; 8];
                let copy_len = hash_blob.len().min(8);
                hash[..copy_len].copy_from_slice(&hash_blob[..copy_len]);
                entries.insert(path, CacheEntry { hash, data });
            }
        }

        Ok(Self {
            entries: RwLock::new(entries),
            pending: Mutex::new(Vec::new()),
            conn: Mutex::new(conn),
            revision: RwLock::new(revision),
        })
    }
}

/// Deserialize a `CacheEntry` back into a `CachedFileFact`.
///
/// Returns `None` if the postcard bytes are malformed.
fn deserialize_entry(entry: &CacheEntry) -> Option<CachedFileFact> {
    postcard::from_bytes(&entry.data).ok()
}

impl FactsCache for SqliteFactsCache {
    fn get_by_path(&self, path: &str) -> Option<CachedFileFact> {
        let entries = self.entries.read().expect("entries lock poisoned");
        entries.get(path).and_then(deserialize_entry)
    }

    fn get_by_content(&self, path: &str, hash: &[u8; 8]) -> Option<CachedFileFact> {
        let entries = self.entries.read().expect("entries lock poisoned");
        entries
            .get(path)
            .filter(|entry| &entry.hash == hash)
            .and_then(deserialize_entry)
    }

    fn put(&self, fact: &CachedFileFact) {
        let mut pending = self.pending.lock().expect("pending lock poisoned");
        pending.push(fact.clone());
    }

    fn flush(&self, head_rev: Option<&str>) {
        let conn = self.conn.lock().expect("conn lock poisoned");
        let mut pending = self.pending.lock().expect("pending lock poisoned");
        let mut entries = self.entries.write().expect("entries lock poisoned");

        conn.execute_batch("BEGIN TRANSACTION")
            .expect("failed to begin transaction");

        for fact in pending.drain(..) {
            let data = postcard::to_allocvec(&fact).expect("failed to serialize CachedFileFact");
            conn.execute(
                "INSERT OR REPLACE INTO facts_cache (path, hash, data) VALUES (?1, ?2, ?3)",
                rusqlite::params![fact.path, fact.content_hash.as_slice(), data],
            )
            .expect("failed to insert fact");

            entries.insert(
                fact.path.clone(),
                CacheEntry {
                    hash: fact.content_hash,
                    data,
                },
            );
        }

        if let Some(rev) = head_rev {
            conn.execute(
                "INSERT OR REPLACE INTO cache_meta (key, value) VALUES ('head_rev', ?1)",
                [rev],
            )
            .expect("failed to update head_rev");
        } else {
            conn.execute("DELETE FROM cache_meta WHERE key = 'head_rev'", [])
                .expect("failed to clear head_rev");
        }

        conn.execute_batch("COMMIT")
            .expect("failed to commit transaction");

        // Update in-memory revision.
        let mut revision = self.revision.write().expect("revision lock poisoned");
        *revision = head_rev.map(String::from);
    }

    fn stored_revision(&self) -> Option<String> {
        let revision = self.revision.read().expect("revision lock poisoned");
        revision.clone()
    }
}
