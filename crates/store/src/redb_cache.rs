//! redb-backed implementation of `FactsCache` with demand-paged reads.
//!
//! `RedbFactsCache` opens a redb database at construction time and serves all
//! reads directly from redb's MVCC page cache — no preload into a `HashMap`.
//! This means memory usage is proportional to the working set (pages accessed),
//! not the total cache size. Multiple rayon threads can call `begin_read()`
//! simultaneously without contention.
//!
//! Writes are buffered in a `pending` vector and flushed to disk in a single
//! write transaction when `flush` is called. redb's COW B-tree ensures only
//! modified pages are written.

use std::path::Path;
use std::sync::Mutex;

use redb::{Database, ReadableTable, TableDefinition};

use crate::traits::FactsCache;
use crate::types::{CachedFileFact, CachedResolution, ResolutionCacheKey};

/// Table storing per-file facts, keyed by workspace-relative path.
///
/// Values are `[8-byte content hash] ++ [postcard-serialized CachedFileFact]`.
/// The hash prefix allows `get_by_content` to reject stale entries without
/// deserializing the full blob.
const FACTS_TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("facts");

/// Table storing specifier resolution results, keyed by postcard-serialized
/// `ResolutionCacheKey` bytes, valued as postcard-serialized `CachedResolution` bytes.
const RESOLVER_TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new("resolver_cache");

/// Table storing cache metadata (schema version, HEAD revision).
///
/// Both keys and values are UTF-8 strings. Known keys:
/// - `"schema_version"` — the schema version string set at open time.
/// - `"head_rev"` — the git HEAD SHA recorded at the last `flush`.
const META_TABLE: TableDefinition<&str, &str> = TableDefinition::new("meta");

/// A redb-backed facts cache with demand-paged reads and incremental writes.
///
/// Unlike `SqliteFactsCache`, this backend does **not** preload all entries
/// into memory at open time. Instead, redb's memory-mapped page cache serves
/// reads on demand, keeping resident memory proportional to the accessed
/// working set rather than the total cache size.
///
/// # Concurrency
///
/// `Database` is `Send + Sync`. Each `get_*` call opens an independent MVCC
/// read transaction, so rayon workers can read concurrently without locking.
/// Writes are serialized through the `pending` mutex and committed in bulk
/// during `flush`.
///
/// # Usage
///
/// ```no_run
/// use filescope_store::redb_cache::RedbFactsCache;
///
/// let cache = RedbFactsCache::open(
///     std::path::Path::new("/tmp/cache.redb"),
///     "1",
/// ).expect("failed to open cache");
/// ```
pub struct RedbFactsCache {
    /// The redb database handle. Shared across threads for concurrent reads.
    db: Database,
    /// Buffered fact writes waiting to be persisted on the next `flush` call.
    pending: Mutex<Vec<CachedFileFact>>,
    /// Buffered resolver cache writes waiting to be persisted on the next `flush` call.
    pending_resolutions: Mutex<Vec<(Vec<u8>, Vec<u8>)>>,
}

impl RedbFactsCache {
    /// Open or create a redb cache at the given path.
    ///
    /// On open this method:
    /// 1. Creates the parent directory if it does not exist.
    /// 2. Opens the redb database file (creating it if absent).
    /// 3. Ensures the `facts` and `meta` tables exist.
    /// 4. Checks the stored `schema_version`; if it differs from
    ///    `schema_version`, all cached facts and the stored revision are
    ///    cleared, and the new version is recorded.
    ///
    /// Returns an error string if any redb operation fails.
    pub fn open(db_path: &Path, schema_version: &str) -> Result<Self, String> {
        // 1. Ensure parent directory exists.
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create parent directory: {e}"))?;
        }

        // 2. Open or create the database.
        let db =
            Database::create(db_path).map_err(|e| format!("failed to open redb database: {e}"))?;

        // 3–4. Check schema version, initialize tables, clear on mismatch.
        {
            let write_txn = db
                .begin_write()
                .map_err(|e| format!("failed to begin write transaction: {e}"))?;

            // Open (or create) both tables so they exist for subsequent reads.
            let needs_clear = {
                let meta = write_txn
                    .open_table(META_TABLE)
                    .map_err(|e| format!("failed to open meta table: {e}"))?;
                let stored = meta
                    .get("schema_version")
                    .map_err(|e| format!("failed to read schema_version: {e}"))?;
                match stored {
                    Some(guard) => guard.value() != schema_version,
                    None => true,
                }
            };

            if needs_clear {
                // Clear facts table by deleting and recreating it.
                let _ = write_txn.delete_table(FACTS_TABLE);
                write_txn
                    .open_table(FACTS_TABLE)
                    .map_err(|e| format!("failed to recreate facts table: {e}"))?;

                // Clear resolver cache table by deleting and recreating it.
                let _ = write_txn.delete_table(RESOLVER_TABLE);
                write_txn
                    .open_table(RESOLVER_TABLE)
                    .map_err(|e| format!("failed to recreate resolver_cache table: {e}"))?;

                // Update schema version and clear head_rev.
                {
                    let mut meta = write_txn
                        .open_table(META_TABLE)
                        .map_err(|e| format!("failed to open meta table: {e}"))?;
                    meta.insert("schema_version", schema_version)
                        .map_err(|e| format!("failed to write schema_version: {e}"))?;
                    meta.remove("head_rev")
                        .map_err(|e| format!("failed to clear head_rev: {e}"))?;
                }
            } else {
                // Ensure the resolver table exists even on matching schema.
                write_txn
                    .open_table(RESOLVER_TABLE)
                    .map_err(|e| format!("failed to open resolver_cache table: {e}"))?;
            }

            write_txn
                .commit()
                .map_err(|e| format!("failed to commit init transaction: {e}"))?;
        }

        Ok(Self {
            db,
            pending: Mutex::new(Vec::new()),
            pending_resolutions: Mutex::new(Vec::new()),
        })
    }
}

/// Encode a `CachedFileFact` into the on-disk value format.
///
/// The value is `[8-byte content_hash] ++ [postcard-serialized CachedFileFact]`.
/// This layout allows `get_by_content` to compare the hash prefix without
/// deserializing the postcard blob.
fn encode_value(fact: &CachedFileFact) -> Vec<u8> {
    let blob = postcard::to_allocvec(fact).expect("failed to serialize CachedFileFact");
    let mut value = Vec::with_capacity(8 + blob.len());
    value.extend_from_slice(&fact.content_hash);
    value.extend_from_slice(&blob);
    value
}

/// Decode the postcard blob from a raw value, skipping the 8-byte hash prefix.
///
/// Returns `None` if the value is too short or the postcard bytes are malformed.
fn decode_fact(raw: &[u8]) -> Option<CachedFileFact> {
    if raw.len() < 8 {
        return None;
    }
    postcard::from_bytes(&raw[8..]).ok()
}

impl FactsCache for RedbFactsCache {
    fn get_by_path(&self, path: &str) -> Option<CachedFileFact> {
        let read_txn = self.db.begin_read().ok()?;
        let table = read_txn.open_table(FACTS_TABLE).ok()?;
        let guard = table.get(path).ok()??;
        decode_fact(guard.value())
    }

    fn get_by_content(&self, path: &str, hash: &[u8; 8]) -> Option<CachedFileFact> {
        let read_txn = self.db.begin_read().ok()?;
        let table = read_txn.open_table(FACTS_TABLE).ok()?;
        let guard = table.get(path).ok()??;
        let raw = guard.value();
        // Compare the 8-byte hash prefix before deserializing.
        if raw.len() < 8 || &raw[..8] != hash {
            return None;
        }
        decode_fact(raw)
    }

    fn put(&self, fact: &CachedFileFact) {
        let mut pending = self.pending.lock().expect("pending lock poisoned");
        pending.push(fact.clone());
    }

    fn flush(&self, head_rev: Option<&str>) {
        let mut pending = self.pending.lock().expect("pending lock poisoned");
        let mut pending_resolutions = self
            .pending_resolutions
            .lock()
            .expect("pending_resolutions lock poisoned");

        let write_txn = self
            .db
            .begin_write()
            .expect("failed to begin write transaction");

        // Write all pending facts.
        {
            let mut facts = write_txn
                .open_table(FACTS_TABLE)
                .expect("failed to open facts table");
            for fact in pending.drain(..) {
                let value = encode_value(&fact);
                facts
                    .insert(fact.path.as_str(), value.as_slice())
                    .expect("failed to insert fact");
            }
        }

        // Write all pending resolver entries.
        {
            let mut resolver = write_txn
                .open_table(RESOLVER_TABLE)
                .expect("failed to open resolver_cache table");
            for (key_bytes, val_bytes) in pending_resolutions.drain(..) {
                resolver
                    .insert(key_bytes.as_slice(), val_bytes.as_slice())
                    .expect("failed to insert resolution");
            }
        }

        // Update or clear head_rev in the meta table.
        {
            let mut meta = write_txn
                .open_table(META_TABLE)
                .expect("failed to open meta table");
            if let Some(rev) = head_rev {
                meta.insert("head_rev", rev)
                    .expect("failed to write head_rev");
            } else {
                meta.remove("head_rev").expect("failed to clear head_rev");
            }
        }

        write_txn.commit().expect("failed to commit transaction");
    }

    fn stored_revision(&self) -> Option<String> {
        let read_txn = self.db.begin_read().ok()?;
        let meta = read_txn.open_table(META_TABLE).ok()?;
        let guard = meta.get("head_rev").ok()??;
        Some(guard.value().to_string())
    }

    fn get_resolution(&self, key: &ResolutionCacheKey) -> Option<CachedResolution> {
        // First check pending (buffered but not yet flushed) entries.
        {
            let pending = self
                .pending_resolutions
                .lock()
                .expect("pending_resolutions lock poisoned");
            let key_bytes = postcard::to_allocvec(key).ok()?;
            for (k, v) in pending.iter().rev() {
                if k == &key_bytes {
                    return postcard::from_bytes(v).ok();
                }
            }
        }

        // Then check the on-disk table.
        let key_bytes = postcard::to_allocvec(key).ok()?;
        let read_txn = self.db.begin_read().ok()?;
        let table = read_txn.open_table(RESOLVER_TABLE).ok()?;
        let guard = table.get(key_bytes.as_slice()).ok()??;
        postcard::from_bytes(guard.value()).ok()
    }

    fn put_resolution(&self, key: &ResolutionCacheKey, resolution: &CachedResolution) {
        let key_bytes = postcard::to_allocvec(key).expect("failed to serialize ResolutionCacheKey");
        let val_bytes =
            postcard::to_allocvec(resolution).expect("failed to serialize CachedResolution");
        let mut pending = self
            .pending_resolutions
            .lock()
            .expect("pending_resolutions lock poisoned");
        pending.push((key_bytes, val_bytes));
    }
}
