//! Flat-file implementation of `FactsCache` backed by a single postcard-serialized file.
//!
//! `FlatFileCache` loads the entire cache into a `HashMap` at open time and
//! writes it back atomically on flush. This avoids the overhead of a database
//! engine (redb, SQLite) while still providing content-addressed lookups and
//! schema-version invalidation.
//!
//! ## On-disk format (v2)
//!
//! ```text
//! [8B magic "FSCACHE\0"]
//! [4B version = 2 LE]
//! [postcard: string_count: u32]
//! [postcard: strings: Vec<String>]        ← interner string table
//! [postcard: schema_version: String]
//! [postcard: head_rev: Option<String>]
//! [postcard: entry_count: u32]
//! [per entry: CompactCachedFileFact]      ← facts with u32 indices
//! ```
//!
//! The string table deduplicates all path, specifier, and binding strings
//! across all entries, dramatically reducing file size and allocation count
//! on load. The table is also exposed via [`FlatFileCache::take_interner`]
//! so the pipeline can seed its `ConcurrentInterner` from the persisted
//! table, eliminating re-interning on warm starts.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use filescope_core::interner::{InternId, Interner};
use rustc_hash::FxHashMap;

use crate::traits::FactsCache;
use crate::types::{
    CachedAnnotation, CachedDynamicImportRecord, CachedExportKind, CachedExportRecord,
    CachedExportedName, CachedFileFact, CachedImportRecord, CachedImportedName,
    CompactCachedAnnotation, CompactCachedDynamicImportRecord, CompactCachedExportKind,
    CompactCachedExportRecord, CompactCachedExportedName, CompactCachedFileFact,
    CompactCachedImportRecord, CompactCachedImportedName, ExtensionIndexCacheFile, GraphCacheFile,
    ResolutionCacheFile, TopologyCacheFile, CACHE_FILE_MAGIC, CACHE_FILE_VERSION,
};

/// Owned OID snapshot entry list used in the pending buffer.
///
/// Each element pairs a workspace-relative path string with a 20-byte git OID.
type OidSnapshotEntries = Vec<(String, [u8; 20])>;

/// Result of streaming-decoding the v2 cache file.
///
/// Contains the git revision (if stored), the pre-built HashMap of cache
/// entries, and the reconstructed interner from the string table.
/// Produced by [`FlatFileCache::decode_streaming`].
struct DecodedCache {
    /// Git HEAD revision stored at the last flush, if any.
    revision: Option<String>,
    /// All cache entries keyed by workspace-relative path.
    entries: HashMap<String, CacheEntry>,
    /// Interner reconstructed from the v2 string table, if present.
    interner: Option<Interner>,
}

/// In-memory representation of a single cache entry.
///
/// Stores the 8-byte content hash alongside the postcard-serialized fact blob
/// so that `get_by_content` can reject stale entries without deserializing.
struct CacheEntry {
    /// 8-byte content hash for fast rejection in `get_by_content`.
    hash: [u8; 8],
    /// Postcard-serialized `CachedFileFact` bytes.
    data: Vec<u8>,
}

/// A flat-file facts cache that loads everything into memory on open and
/// writes back atomically on flush.
///
/// All entries live in a `HashMap` behind a `RwLock`, giving concurrent
/// read access from multiple threads. Writes are buffered in a `pending`
/// vector and merged into the map during `flush`.
///
/// # File format (v2)
///
/// The cache file starts with an 8-byte magic (`b"FSCACHE\0"`) followed by
/// a 4-byte little-endian format version (2). The payload contains a
/// string table, the schema version, the stored git revision, and
/// compact entries that reference strings by u32 index.
///
/// An optional OID snapshot file (`<cache>.oids`) stores the git object IDs
/// recorded at the last index run. Its binary format is:
/// `[4-byte count LE] [per entry: 2-byte path_len LE, path bytes, 20-byte OID]`
///
/// Resolution and graph caches are stored as plain postcard bytes in
/// `<cache>.resolutions` and `<cache>.graph` respectively.
///
/// # Usage
///
/// ```no_run
/// use filescope_store::flat_file::FlatFileCache;
///
/// let cache = FlatFileCache::open(
///     std::path::Path::new("/tmp/cache.bin"),
///     "1",
/// ).expect("failed to open cache");
/// ```
pub struct FlatFileCache {
    /// Path to the cache file on disk.
    file_path: PathBuf,
    /// In-memory entries, keyed by workspace-relative path.
    entries: RwLock<HashMap<String, CacheEntry>>,
    /// Buffered writes waiting for the next `flush`.
    pending: Mutex<Vec<CachedFileFact>>,
    /// Buffered OID snapshot waiting for the next `flush`.
    pending_oid_snapshot: Mutex<Option<OidSnapshotEntries>>,
    /// Buffered resolution cache waiting for the next `flush`.
    pending_resolution_cache: Mutex<Option<ResolutionCacheFile>>,
    /// Buffered graph cache waiting for the next `flush`.
    pending_graph_cache: Mutex<Option<GraphCacheFile>>,
    /// Buffered extension index cache waiting for the next `flush`.
    pending_ext_index_cache: Mutex<Option<ExtensionIndexCacheFile>>,
    /// Buffered topology cache waiting for the next `flush`.
    pending_topology_cache: Mutex<Option<TopologyCacheFile>>,
    /// Schema version string used for invalidation.
    schema_version: String,
    /// Stored git revision from the last flush.
    revision: RwLock<Option<String>>,
    /// Interner reconstructed from the v2 string table on load.
    ///
    /// Wrapped in `Mutex<Option<>>` so `take_interner()` can move it out
    /// exactly once. `None` after the first `take_interner()` call or when
    /// the cache was empty / v1 format.
    loaded_interner: Mutex<Option<Interner>>,
}

impl FlatFileCache {
    /// Open or create a flat-file cache at the given path.
    ///
    /// On open this method:
    /// 1. Creates the parent directory if it does not exist.
    /// 2. Reads the file (if it exists), validates the magic and version header.
    /// 3. Reads the v2 string table, builds an `Interner`, then streams
    ///    compact entries into the HashMap.
    /// 4. If the stored `schema_version` differs from the provided one, the
    ///    cache is treated as empty.
    /// 5. If the file is missing, corrupted, or has wrong magic/version, the
    ///    cache starts empty.
    ///
    /// Returns an error string only if the parent directory cannot be created.
    pub fn open(file_path: &Path, schema_version: &str) -> Result<Self, String> {
        // Ensure parent directory exists.
        if let Some(parent) = file_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create parent directory: {e}"))?;
        }

        let (entries, revision, interner) = if let Ok(raw) = std::fs::read(file_path) {
            match Self::decode_streaming(&raw, schema_version) {
                Some(decoded) => (decoded.entries, decoded.revision, decoded.interner),
                None => (HashMap::new(), None, None),
            }
        } else {
            (HashMap::new(), None, None)
        };

        Ok(Self {
            file_path: file_path.to_path_buf(),
            entries: RwLock::new(entries),
            pending: Mutex::new(Vec::new()),
            pending_oid_snapshot: Mutex::new(None),
            pending_resolution_cache: Mutex::new(None),
            pending_graph_cache: Mutex::new(None),
            pending_ext_index_cache: Mutex::new(None),
            pending_topology_cache: Mutex::new(None),
            schema_version: schema_version.to_string(),
            revision: RwLock::new(revision),
            loaded_interner: Mutex::new(interner),
        })
    }

    /// Stream-decode a v2 cache file directly into a HashMap and Interner.
    ///
    /// The v2 format stores a string table before the entries. Each entry
    /// uses `CompactCachedFileFact` with u32 indices into that table. On
    /// load, each compact entry is converted back to `CachedFileFact` (with
    /// owned Strings) and postcard-serialized for the in-memory `CacheEntry`
    /// representation. The string table is also assembled into an `Interner`
    /// that can be taken via `take_interner()`.
    ///
    /// Returns `None` if any validation or deserialization step fails,
    /// triggering a cold-start with an empty cache.
    fn decode_streaming(raw: &[u8], schema_version: &str) -> Option<DecodedCache> {
        // Need at least 12 bytes: 8 magic + 4 version.
        if raw.len() < 12 {
            return None;
        }
        if &raw[..8] != CACHE_FILE_MAGIC {
            return None;
        }
        let version = u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]);
        if version != CACHE_FILE_VERSION {
            return None;
        }

        let payload = &raw[12..];

        // 1. Read string table.
        let (string_count, remainder): (u32, &[u8]) = Self::decode_varint(payload)?;
        let (strings, remainder): (Vec<String>, &[u8]) =
            postcard::take_from_bytes(remainder).ok()?;
        if strings.len() != string_count as usize {
            return None;
        }

        // 2. Build the Interner from the string table.
        let mut map = FxHashMap::with_capacity_and_hasher(strings.len(), Default::default());
        for (idx, s) in strings.iter().enumerate() {
            map.insert(s.clone(), InternId(idx as u32));
        }
        let interner = Interner::from_parts(map, strings.clone());

        // 3. Read schema_version and head_rev.
        let (stored_schema, remainder): (String, &[u8]) =
            postcard::take_from_bytes(remainder).ok()?;
        if stored_schema != schema_version {
            return None;
        }

        let (head_rev, remainder): (Option<String>, &[u8]) =
            postcard::take_from_bytes(remainder).ok()?;

        // 4. Read entry count and compact entries.
        let (entry_count, mut remainder): (u32, &[u8]) = Self::decode_varint(remainder)?;

        let mut entries = HashMap::with_capacity(entry_count as usize);
        for _ in 0..entry_count {
            let (compact, rest): (CompactCachedFileFact, &[u8]) =
                postcard::take_from_bytes(remainder).ok()?;
            remainder = rest;

            let fact = compact_to_cached(&compact, &strings)?;
            let data =
                postcard::to_allocvec(&fact).expect("failed to serialize CachedFileFact on load");
            entries.insert(
                fact.path.clone(),
                CacheEntry {
                    hash: fact.content_hash,
                    data,
                },
            );
        }

        Some(DecodedCache {
            revision: head_rev,
            entries,
            interner: Some(interner),
        })
    }

    /// Decode a postcard varint (LEB128-style) from the front of a byte slice.
    ///
    /// Postcard uses a variable-length encoding where each byte contributes
    /// 7 data bits and the MSB signals continuation. Returns the decoded u32
    /// and the remaining bytes, or `None` if the slice is too short or the
    /// varint exceeds 5 bytes.
    fn decode_varint(bytes: &[u8]) -> Option<(u32, &[u8])> {
        let mut result: u32 = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            if i >= 5 {
                // Varint too long for u32.
                return None;
            }
            result |= ((byte & 0x7F) as u32) << (7 * i);
            if byte & 0x80 == 0 {
                return Some((result, &bytes[i + 1..]));
            }
        }
        None
    }

    /// Return the path where the OID snapshot file is stored.
    ///
    /// The snapshot is kept next to the main cache file with a `.oids`
    /// extension, e.g. `/tmp/cache.oids` for `/tmp/cache.bin`.
    fn oid_snapshot_path(&self) -> PathBuf {
        self.file_path.with_extension("oids")
    }

    /// Return the path where the resolution cache file is stored.
    ///
    /// Kept next to the main cache file with a `.resolutions` extension,
    /// e.g. `.filescope/cache.resolutions` for `.filescope/cache.bin`.
    fn resolution_cache_path(&self) -> PathBuf {
        self.file_path.with_extension("resolutions")
    }

    /// Return the path where the graph cache file is stored.
    ///
    /// Kept next to the main cache file with a `.graph` extension,
    /// e.g. `.filescope/cache.graph` for `.filescope/cache.bin`.
    fn graph_cache_path(&self) -> PathBuf {
        self.file_path.with_extension("graph")
    }

    /// Return the path where the extension index cache file is stored.
    ///
    /// Kept next to the main cache file with a `.ext-index` extension,
    /// e.g. `.filescope/cache.ext-index` for `.filescope/cache.bin`.
    fn ext_index_cache_path(&self) -> PathBuf {
        self.file_path.with_extension("ext-index")
    }

    /// Return the path where the topology cache file is stored.
    ///
    /// Kept next to the main cache file with a `.topology` extension,
    /// e.g. `.filescope/cache.topology` for `.filescope/cache.bin`.
    fn topology_cache_path(&self) -> PathBuf {
        self.file_path.with_extension("topology")
    }

    /// Write a postcard-serialized value to a path atomically via temp+fsync+rename.
    ///
    /// The temp file is given a `.tmp` extension derived from the target path.
    /// I/O errors are printed to stderr rather than panicking — cache writes
    /// are best-effort and a failed flush just means a cold start next run.
    fn atomic_write_postcard<T: serde::Serialize>(path: &Path, value: &T, label: &str) {
        let encoded = match postcard::to_allocvec(value) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("filescope: {label} serialize failed: {e}");
                return;
            }
        };
        let file_name = path
            .file_name()
            .expect("cache path must have a file name")
            .to_string_lossy();
        let tmp_path = path.with_file_name(format!("{file_name}.tmp"));
        match std::fs::File::create(&tmp_path) {
            Ok(mut f) => {
                if f.write_all(&encoded).is_ok() && f.sync_all().is_ok() {
                    drop(f);
                    if let Err(e) = std::fs::rename(&tmp_path, path) {
                        eprintln!("filescope: {label} flush failed (rename): {e}");
                    }
                } else {
                    eprintln!("filescope: {label} flush failed (write/fsync)");
                }
            }
            Err(e) => {
                eprintln!("filescope: {label} flush failed (create): {e}");
            }
        }
    }

    /// Encode an OID snapshot to its binary representation.
    ///
    /// Binary format:
    /// `[4-byte count LE] [per entry: 2-byte path_len LE, path bytes, 20-byte OID]`
    fn encode_oid_snapshot(entries: &OidSnapshotEntries) -> Vec<u8> {
        let count = entries.len() as u32;
        // Pre-allocate: 4 bytes count + per entry (2 + path_len + 20).
        let total = 4 + entries.iter().map(|(p, _)| 2 + p.len() + 20).sum::<usize>();
        let mut buf = Vec::with_capacity(total);
        buf.extend_from_slice(&count.to_le_bytes());
        for (path, oid) in entries {
            let path_len = path.len() as u16;
            buf.extend_from_slice(&path_len.to_le_bytes());
            buf.extend_from_slice(path.as_bytes());
            buf.extend_from_slice(oid);
        }
        buf
    }

    /// Decode an OID snapshot from its binary representation.
    ///
    /// Returns `None` if the bytes are too short or malformed. On success
    /// returns a `HashMap` mapping path strings to 20-byte OIDs.
    fn decode_oid_snapshot(data: &[u8]) -> Option<HashMap<String, [u8; 20]>> {
        if data.len() < 4 {
            return None;
        }
        let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
        let mut pos = 4;
        let mut map = HashMap::with_capacity(count);
        for _ in 0..count {
            if pos + 2 > data.len() {
                return None;
            }
            let path_len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
            pos += 2;
            if pos + path_len + 20 > data.len() {
                return None;
            }
            let path = std::str::from_utf8(&data[pos..pos + path_len])
                .ok()?
                .to_string();
            pos += path_len;
            let mut oid = [0u8; 20];
            oid.copy_from_slice(&data[pos..pos + 20]);
            pos += 20;
            map.insert(path, oid);
        }
        Some(map)
    }
}

impl FactsCache for FlatFileCache {
    /// Tier 1: look up by path alone, returning the cached fact if present.
    ///
    /// Deserializes the postcard blob on every call. Returns `None` if the
    /// path is not in the cache or the blob is malformed.
    fn get_by_path(&self, path: &str) -> Option<CachedFileFact> {
        let entries = self.entries.read().expect("entries lock poisoned");
        let entry = entries.get(path)?;
        postcard::from_bytes(&entry.data).ok()
    }

    /// Tier 2: look up by path + content hash.
    ///
    /// Compares the stored 8-byte hash before deserializing, avoiding the
    /// cost of postcard decoding for stale entries.
    fn get_by_content(&self, path: &str, hash: &[u8; 8]) -> Option<CachedFileFact> {
        let entries = self.entries.read().expect("entries lock poisoned");
        let entry = entries.get(path)?;
        if &entry.hash != hash {
            return None;
        }
        postcard::from_bytes(&entry.data).ok()
    }

    /// Buffer a fact for later persistence.
    ///
    /// The fact is appended to an internal pending list and only written to
    /// disk when [`flush`] is called.
    fn put(&self, fact: &CachedFileFact) {
        let mut pending = self.pending.lock().expect("pending lock poisoned");
        pending.push(fact.clone());
    }

    /// Persist all buffered writes in v2 format and update the stored git revision.
    ///
    /// Merges pending facts into the in-memory map, builds a string table from
    /// all entries, converts each `CachedFileFact` to `CompactCachedFileFact`,
    /// and writes the v2 binary format atomically (temp + fsync + rename).
    ///
    /// Also flushes OID snapshot, resolution cache, and graph cache if buffered.
    fn flush(&self, head_rev: Option<&str>) {
        let mut pending = self.pending.lock().expect("pending lock poisoned");
        let mut entries = self.entries.write().expect("entries lock poisoned");

        // Merge pending into entries.
        for fact in pending.drain(..) {
            let data = postcard::to_allocvec(&fact).expect("failed to serialize CachedFileFact");
            entries.insert(
                fact.path.clone(),
                CacheEntry {
                    hash: fact.content_hash,
                    data,
                },
            );
        }

        // Build the string table from all entries.
        let (string_table, string_map) = build_string_table(&entries);

        // Convert each entry to compact format.
        let mut compact_entries = Vec::with_capacity(entries.len());
        for (_path, entry) in entries.iter() {
            let fact: CachedFileFact =
                postcard::from_bytes(&entry.data).expect("corrupt in-memory cache entry");
            compact_entries.push(cached_to_compact(&fact, &string_map));
        }

        // Serialize v2 format: magic + version + string_table + schema + head_rev + entries.
        let string_count_bytes = encode_varint(string_table.len() as u32);
        let strings_bytes =
            postcard::to_allocvec(&string_table).expect("failed to serialize string table");
        let schema_bytes = postcard::to_allocvec(&self.schema_version)
            .expect("failed to serialize schema_version");
        let head_rev_opt: Option<String> = head_rev.map(String::from);
        let head_rev_bytes =
            postcard::to_allocvec(&head_rev_opt).expect("failed to serialize head_rev");
        let entry_count_bytes = encode_varint(compact_entries.len() as u32);

        // Pre-compute total size for the buffer.
        let mut entry_bytes_total = 0usize;
        let mut entry_blobs: Vec<Vec<u8>> = Vec::with_capacity(compact_entries.len());
        for compact in &compact_entries {
            let blob =
                postcard::to_allocvec(compact).expect("failed to serialize CompactCachedFileFact");
            entry_bytes_total += blob.len();
            entry_blobs.push(blob);
        }

        let total = 12
            + string_count_bytes.len()
            + strings_bytes.len()
            + schema_bytes.len()
            + head_rev_bytes.len()
            + entry_count_bytes.len()
            + entry_bytes_total;

        let mut buf = Vec::with_capacity(total);
        buf.extend_from_slice(CACHE_FILE_MAGIC);
        buf.extend_from_slice(&CACHE_FILE_VERSION.to_le_bytes());
        buf.extend_from_slice(&string_count_bytes);
        buf.extend_from_slice(&strings_bytes);
        buf.extend_from_slice(&schema_bytes);
        buf.extend_from_slice(&head_rev_bytes);
        buf.extend_from_slice(&entry_count_bytes);
        for blob in &entry_blobs {
            buf.extend_from_slice(blob);
        }

        // Write to temp file, fsync, atomic rename.
        // I/O errors are logged rather than panicking — the cache is best-effort
        // and a failed flush just means a cold start on the next invocation.
        let tmp_path = self.file_path.with_extension("tmp");
        let mut file = match std::fs::File::create(&tmp_path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("filescope: cache flush failed (create): {e}");
                return;
            }
        };
        if let Err(e) = file.write_all(&buf) {
            eprintln!("filescope: cache flush failed (write): {e}");
            return;
        }
        if let Err(e) = file.sync_all() {
            eprintln!("filescope: cache flush failed (fsync): {e}");
            return;
        }
        drop(file);
        if let Err(e) = std::fs::rename(&tmp_path, &self.file_path) {
            eprintln!("filescope: cache flush failed (rename): {e}");
            return;
        }

        // Update in-memory revision.
        let mut revision = self.revision.write().expect("revision lock poisoned");
        *revision = head_rev.map(String::from);

        // Write pending OID snapshot if present.
        let mut oid_pending = self
            .pending_oid_snapshot
            .lock()
            .expect("pending_oid_snapshot lock poisoned");
        if let Some(snapshot) = oid_pending.take() {
            let encoded = Self::encode_oid_snapshot(&snapshot);
            let oids_path = self.oid_snapshot_path();
            let oids_tmp = oids_path.with_extension("oids.tmp");
            match std::fs::File::create(&oids_tmp) {
                Ok(mut f) => {
                    if f.write_all(&encoded).is_ok() && f.sync_all().is_ok() {
                        drop(f);
                        if let Err(e) = std::fs::rename(&oids_tmp, &oids_path) {
                            eprintln!("filescope: oid snapshot flush failed (rename): {e}");
                        }
                    } else {
                        eprintln!("filescope: oid snapshot flush failed (write/fsync)");
                    }
                }
                Err(e) => {
                    eprintln!("filescope: oid snapshot flush failed (create): {e}");
                }
            }
        }

        // Write pending resolution cache if present.
        let mut res_pending = self
            .pending_resolution_cache
            .lock()
            .expect("pending_resolution_cache lock poisoned");
        if let Some(cache) = res_pending.take() {
            let path = self.resolution_cache_path();
            Self::atomic_write_postcard(&path, &cache, "resolution cache");
        }

        // Write pending graph cache if present.
        let mut graph_pending = self
            .pending_graph_cache
            .lock()
            .expect("pending_graph_cache lock poisoned");
        if let Some(cache) = graph_pending.take() {
            let path = self.graph_cache_path();
            Self::atomic_write_postcard(&path, &cache, "graph cache");
        }

        // Write pending extension index cache if present.
        let mut ext_pending = self
            .pending_ext_index_cache
            .lock()
            .expect("pending_ext_index_cache lock poisoned");
        if let Some(cache) = ext_pending.take() {
            let path = self.ext_index_cache_path();
            Self::atomic_write_postcard(&path, &cache, "extension index cache");
        }

        // Write pending topology cache if present.
        let mut topo_pending = self
            .pending_topology_cache
            .lock()
            .expect("pending_topology_cache lock poisoned");
        if let Some(cache) = topo_pending.take() {
            let path = self.topology_cache_path();
            Self::atomic_write_postcard(&path, &cache, "topology cache");
        }
    }

    /// Return the stored git revision from the last flush.
    ///
    /// Returns `None` if no flush has occurred, or if the last flush was
    /// called with `None`.
    fn stored_revision(&self) -> Option<String> {
        let revision = self.revision.read().expect("revision lock poisoned");
        revision.clone()
    }

    /// Buffer an OID snapshot to be written on the next `flush`.
    ///
    /// The entries are cloned from the caller's slices into owned storage.
    /// Calling this method multiple times before `flush` replaces the previous
    /// snapshot; only the last call's data is persisted.
    fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]) {
        let owned: Vec<(String, [u8; 20])> = entries
            .iter()
            .map(|(path, oid)| (path.to_string(), **oid))
            .collect();
        let mut guard = self
            .pending_oid_snapshot
            .lock()
            .expect("pending_oid_snapshot lock poisoned");
        *guard = Some(owned);
    }

    /// Load the OID snapshot written by the last `flush`.
    ///
    /// Reads the `.oids` file from disk and decodes the binary format. Returns
    /// `None` if the file does not exist or is malformed.
    fn load_oid_snapshot(&self) -> Option<std::collections::HashMap<String, [u8; 20]>> {
        let data = std::fs::read(self.oid_snapshot_path()).ok()?;
        Self::decode_oid_snapshot(&data)
    }

    /// Load the resolution cache from `.filescope/cache.resolutions`.
    ///
    /// Reads and postcard-deserializes the file. Returns `None` if the file
    /// does not exist or is malformed. The caller must verify the
    /// `invalidation_key` before using the returned entries.
    fn load_resolution_cache(&self) -> Option<crate::types::ResolutionCacheFile> {
        let data = std::fs::read(self.resolution_cache_path()).ok()?;
        postcard::from_bytes(&data).ok()
    }

    /// Buffer a resolution cache for atomic write on the next `flush`.
    ///
    /// Replaces any previously buffered resolution cache. The actual write
    /// to `.filescope/cache.resolutions` happens in `flush`.
    fn store_resolution_cache(&self, cache: &crate::types::ResolutionCacheFile) {
        let mut guard = self
            .pending_resolution_cache
            .lock()
            .expect("pending_resolution_cache lock poisoned");
        *guard = Some(cache.clone());
    }

    /// Load the graph cache from `.filescope/cache.graph`.
    ///
    /// Reads and postcard-deserializes the file. Returns `None` if the file
    /// does not exist or is malformed. The caller must verify the
    /// `invalidation_key` before using the returned data.
    fn load_graph_cache(&self) -> Option<crate::types::GraphCacheFile> {
        let data = std::fs::read(self.graph_cache_path()).ok()?;
        postcard::from_bytes(&data).ok()
    }

    /// Buffer a graph cache for atomic write on the next `flush`.
    ///
    /// Replaces any previously buffered graph cache. The actual write
    /// to `.filescope/cache.graph` happens in `flush`.
    fn store_graph_cache(&self, cache: &crate::types::GraphCacheFile) {
        let mut guard = self
            .pending_graph_cache
            .lock()
            .expect("pending_graph_cache lock poisoned");
        *guard = Some(cache.clone());
    }

    /// Load the extension index cache from `.filescope/cache.ext-index`.
    ///
    /// Reads and postcard-deserializes the file. Returns `None` if the file
    /// does not exist or is malformed. The caller must verify the
    /// `invalidation_key` against the current file set hash before using
    /// the returned entries.
    fn load_extension_index_cache(&self) -> Option<crate::types::ExtensionIndexCacheFile> {
        let data = std::fs::read(self.ext_index_cache_path()).ok()?;
        postcard::from_bytes(&data).ok()
    }

    /// Buffer an extension index cache for atomic write on the next `flush`.
    ///
    /// Replaces any previously buffered extension index cache. The actual write
    /// to `.filescope/cache.ext-index` happens in `flush`.
    fn store_extension_index_cache(&self, cache: &crate::types::ExtensionIndexCacheFile) {
        let mut guard = self
            .pending_ext_index_cache
            .lock()
            .expect("pending_ext_index_cache lock poisoned");
        *guard = Some(cache.clone());
    }

    /// Load the topology cache from `.filescope/cache.topology`.
    ///
    /// Reads and postcard-deserializes the file. Returns `None` if the file
    /// does not exist or is malformed. The caller must verify the
    /// `invalidation_key` against the current file set + package.json hashes
    /// before using the returned topology.
    fn load_topology_cache(&self) -> Option<crate::types::TopologyCacheFile> {
        let data = std::fs::read(self.topology_cache_path()).ok()?;
        postcard::from_bytes(&data).ok()
    }

    /// Buffer a topology cache for atomic write on the next `flush`.
    ///
    /// Replaces any previously buffered topology cache. The actual write
    /// to `.filescope/cache.topology` happens in `flush`.
    fn store_topology_cache(&self, cache: &crate::types::TopologyCacheFile) {
        let mut guard = self
            .pending_topology_cache
            .lock()
            .expect("pending_topology_cache lock poisoned");
        *guard = Some(cache.clone());
    }

    /// Take the interner reconstructed from the v2 string table.
    ///
    /// Returns `Some(Interner)` exactly once after `open()` loaded a v2 cache
    /// file. All subsequent calls return `None`. When the cache file was empty,
    /// corrupt, or v1 format, the first call also returns `None`.
    fn take_interner(&self) -> Option<Interner> {
        let mut guard = self
            .loaded_interner
            .lock()
            .expect("loaded_interner lock poisoned");
        guard.take()
    }
}

// ─── Private helper functions for v2 compact ↔ full conversion ──────────────

/// Encode a u32 as a postcard-compatible varint (LEB128).
///
/// Returns a small `Vec<u8>` (1–5 bytes) suitable for writing directly
/// into the v2 binary stream before a sequence of postcard-serialized items.
fn encode_varint(mut value: u32) -> Vec<u8> {
    let mut buf = Vec::with_capacity(5);
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        buf.push(byte);
        if value == 0 {
            break;
        }
    }
    buf
}

/// Convert a compact (u32-indexed) cached file fact back to the full format.
///
/// Resolves every u32 index through the provided string table slice. Returns
/// `None` if any index is out of bounds, triggering a cold-start discard.
fn compact_to_cached(
    compact: &CompactCachedFileFact,
    strings: &[String],
) -> Option<CachedFileFact> {
    let resolve = |idx: u32| -> Option<&String> { strings.get(idx as usize) };

    let imports = compact
        .imports
        .iter()
        .map(|imp| {
            let names = imp
                .names
                .iter()
                .map(|n| {
                    Some(CachedImportedName {
                        local: resolve(n.local)?.clone(),
                        imported: resolve(n.imported)?.clone(),
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some(CachedImportRecord {
                specifier: resolve(imp.specifier)?.clone(),
                names,
                default: match imp.default {
                    Some(idx) => Some(resolve(idx)?.clone()),
                    None => None,
                },
                namespace: match imp.namespace {
                    Some(idx) => Some(resolve(idx)?.clone()),
                    None => None,
                },
                is_type_only: imp.is_type_only,
                is_side_effect: imp.is_side_effect,
                span: imp.span,
            })
        })
        .collect::<Option<Vec<_>>>()?;

    let exports = compact
        .exports
        .iter()
        .map(|exp| {
            let kind = match &exp.kind {
                CompactCachedExportKind::Named => CachedExportKind::Named,
                CompactCachedExportKind::Default => CachedExportKind::Default,
                CompactCachedExportKind::ReExportNamed { source } => {
                    CachedExportKind::ReExportNamed {
                        source: resolve(*source)?.clone(),
                    }
                }
                CompactCachedExportKind::ReExportWildcard { source } => {
                    CachedExportKind::ReExportWildcard {
                        source: resolve(*source)?.clone(),
                    }
                }
                CompactCachedExportKind::ReExportNamespace { source, namespace } => {
                    CachedExportKind::ReExportNamespace {
                        source: resolve(*source)?.clone(),
                        namespace: resolve(*namespace)?.clone(),
                    }
                }
            };
            let names = exp
                .names
                .iter()
                .map(|n| {
                    Some(CachedExportedName {
                        local: resolve(n.local)?.clone(),
                        exported: resolve(n.exported)?.clone(),
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Some(CachedExportRecord {
                kind,
                names,
                is_type_only: exp.is_type_only,
                span: exp.span,
            })
        })
        .collect::<Option<Vec<_>>>()?;

    let dynamic_imports = compact
        .dynamic_imports
        .iter()
        .map(|di| {
            Some(CachedDynamicImportRecord {
                specifier: resolve(di.specifier)?.clone(),
                span: di.span,
            })
        })
        .collect::<Option<Vec<_>>>()?;

    let annotations = compact
        .annotations
        .iter()
        .map(|ann| {
            Some(CachedAnnotation {
                key: resolve(ann.key)?.clone(),
                value: ann.value.clone(),
            })
        })
        .collect::<Option<Vec<_>>>()?;

    Some(CachedFileFact {
        path: resolve(compact.path)?.clone(),
        content_hash: compact.content_hash,
        category: compact.category,
        imports,
        exports,
        dynamic_imports,
        annotations,
        collector_fingerprint: compact.collector_fingerprint,
    })
}

/// Convert a full cached file fact to the compact (u32-indexed) format.
///
/// Every string field is looked up in `string_map` to obtain its u32 index.
/// Panics if a string is missing from the map, which should never happen
/// because `build_string_table` collects all strings first.
fn cached_to_compact(
    cached: &CachedFileFact,
    string_map: &HashMap<String, u32>,
) -> CompactCachedFileFact {
    let idx = |s: &str| -> u32 {
        *string_map
            .get(s)
            .expect("string missing from string table during compact conversion")
    };

    let imports = cached
        .imports
        .iter()
        .map(|imp| CompactCachedImportRecord {
            specifier: idx(&imp.specifier),
            names: imp
                .names
                .iter()
                .map(|n| CompactCachedImportedName {
                    local: idx(&n.local),
                    imported: idx(&n.imported),
                })
                .collect(),
            default: imp.default.as_ref().map(|s| idx(s)),
            namespace: imp.namespace.as_ref().map(|s| idx(s)),
            is_type_only: imp.is_type_only,
            is_side_effect: imp.is_side_effect,
            span: imp.span,
        })
        .collect();

    let exports = cached
        .exports
        .iter()
        .map(|exp| {
            let kind = match &exp.kind {
                CachedExportKind::Named => CompactCachedExportKind::Named,
                CachedExportKind::Default => CompactCachedExportKind::Default,
                CachedExportKind::ReExportNamed { source } => {
                    CompactCachedExportKind::ReExportNamed {
                        source: idx(source),
                    }
                }
                CachedExportKind::ReExportWildcard { source } => {
                    CompactCachedExportKind::ReExportWildcard {
                        source: idx(source),
                    }
                }
                CachedExportKind::ReExportNamespace { source, namespace } => {
                    CompactCachedExportKind::ReExportNamespace {
                        source: idx(source),
                        namespace: idx(namespace),
                    }
                }
            };
            CompactCachedExportRecord {
                kind,
                names: exp
                    .names
                    .iter()
                    .map(|n| CompactCachedExportedName {
                        local: idx(&n.local),
                        exported: idx(&n.exported),
                    })
                    .collect(),
                is_type_only: exp.is_type_only,
                span: exp.span,
            }
        })
        .collect();

    let dynamic_imports = cached
        .dynamic_imports
        .iter()
        .map(|di| CompactCachedDynamicImportRecord {
            specifier: idx(&di.specifier),
            span: di.span,
        })
        .collect();

    let annotations = cached
        .annotations
        .iter()
        .map(|ann| CompactCachedAnnotation {
            key: idx(&ann.key),
            value: ann.value.clone(),
        })
        .collect();

    CompactCachedFileFact {
        path: idx(&cached.path),
        content_hash: cached.content_hash,
        category: cached.category,
        imports,
        exports,
        dynamic_imports,
        annotations,
        collector_fingerprint: cached.collector_fingerprint,
    }
}

/// Build a deduplicated string table from all in-memory cache entries.
///
/// Iterates over every `CacheEntry`, deserializes its `CachedFileFact`, and
/// collects every string field (path, specifiers, bindings, annotation keys,
/// export sources, etc.) into a deduplication set. Returns the ordered string
/// vector and a lookup map from string to u32 index.
fn build_string_table(
    entries: &HashMap<String, CacheEntry>,
) -> (Vec<String>, HashMap<String, u32>) {
    let mut seen: HashMap<String, u32> = HashMap::new();
    let mut strings: Vec<String> = Vec::new();

    let mut add = |s: &str| {
        if !seen.contains_key(s) {
            let idx = strings.len() as u32;
            seen.insert(s.to_owned(), idx);
            strings.push(s.to_owned());
        }
    };

    for (path, entry) in entries {
        add(path);
        if let Ok(fact) = postcard::from_bytes::<CachedFileFact>(&entry.data) {
            // Path is already added above, but the fact.path should match.
            add(&fact.path);
            for imp in &fact.imports {
                add(&imp.specifier);
                for n in &imp.names {
                    add(&n.local);
                    add(&n.imported);
                }
                if let Some(ref d) = imp.default {
                    add(d);
                }
                if let Some(ref ns) = imp.namespace {
                    add(ns);
                }
            }
            for exp in &fact.exports {
                match &exp.kind {
                    CachedExportKind::Named | CachedExportKind::Default => {}
                    CachedExportKind::ReExportNamed { source }
                    | CachedExportKind::ReExportWildcard { source } => {
                        add(source);
                    }
                    CachedExportKind::ReExportNamespace { source, namespace } => {
                        add(source);
                        add(namespace);
                    }
                }
                for n in &exp.names {
                    add(&n.local);
                    add(&n.exported);
                }
            }
            for di in &fact.dynamic_imports {
                add(&di.specifier);
            }
            for ann in &fact.annotations {
                add(&ann.key);
            }
        }
    }

    (strings, seen)
}
