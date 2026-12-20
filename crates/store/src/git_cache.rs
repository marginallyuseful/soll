//! Git-aware cache orchestrator that combines blob store, manifests, and git ODB.
//!
//! [`GitCache`] is the top-level caching entry point for git-based workflows. It
//! lives inside `.git/soll/` (shared across worktrees via the git common dir)
//! and provides:
//!
//! - **Blob storage** via [`BlobStore`] for content-addressed file facts
//! - **Manifest resolution** with commit ancestry walking for incremental cache hits
//! - **Dirty-tree detection** by comparing git index OIDs against HEAD tree OIDs
//!
//! # Directory layout
//!
//! ```text
//! .git/soll/
//!   manifests/        # per-commit manifest files
//!   packs/            # pack files for CI transfer
//!   blobs/            # LMDB env (data.mdb + lock.mdb)
//! ```

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use soll_git_index::{GitIndex, WorkingTreeScan};
use soll_git_odb::GitOdb;

use crate::blob_store::BlobStore;
use crate::manifest::{read_manifest, write_manifest};
use crate::traits::BlobCache;
use crate::types::{
    CachedFileFact, Manifest, ResolutionCacheEntry, ResolvedManifest, CACHE_SCHEMA_VERSION,
};

/// Context-dependent cache data to embed in a manifest write.
///
/// Groups the optional caches that travel alongside file entries in v2
/// manifests. Using a struct avoids a long positional argument list on
/// [`GitCache::write_manifest`].
pub struct ManifestWriteData {
    /// xxHash3-64 hash of the `SollConfig` at write time.
    pub config_hash: u64,
    /// Resolution cache entries from this build.
    pub resolutions: Option<Vec<ResolutionCacheEntry>>,
    /// Postcard-serialized `GraphCacheFile` from this build.
    pub graph_bytes: Option<Vec<u8>>,
    /// Extension index entries: `(specifier_key, resolved_path)`.
    pub extension_index: Option<Vec<(String, String)>>,
    /// Postcard-serialized `WorkspaceTopology` from this build.
    pub topology_bytes: Option<Vec<u8>>,
    /// Persisted interner string table ordered by `InternId`.
    pub interner_strings: Option<Vec<String>>,
    /// Hash of every resolution input at write time.
    pub resolution_stamp: Option<[u8; 8]>,
}

/// Git-aware cache orchestrator combining blob store, manifests, and git ODB.
///
/// `GitCache` coordinates all three layers of the git-based caching strategy:
///
/// 1. **ODB** — reads git objects (commits, trees) without shelling out to `git`
/// 2. **Manifests** — per-commit indexes mapping file paths to content hashes
/// 3. **Blob store** — content-addressed storage for parsed file facts
///
/// The cache directory is placed inside `.git/soll/` in the git common
/// directory, so it is automatically shared across worktrees.
pub struct GitCache {
    /// Content-addressed fact store backed by LMDB.
    blob_store: BlobStore,
    /// Directory containing per-commit manifest files.
    manifests_dir: PathBuf,
    /// Directory for pack files used in CI artifact transfer.
    packs_dir: PathBuf,
    /// Read-only handle to the git object database.
    odb: GitOdb,
    /// The worktree-specific git directory (e.g. `.git` or `.git/worktrees/<name>`).
    ///
    /// Used to locate the per-worktree index file for dirty-tree detection.
    git_dir: PathBuf,
}

impl GitCache {
    /// Open (or create) a git cache for the repository at `root`.
    ///
    /// Locates the git common directory, creates the `.git/soll/{manifests,packs,blobs}`
    /// directory tree if it does not already exist, and opens the LMDB blob store.
    ///
    /// Returns `None` if `root` is not inside a git repository or if any of the
    /// underlying stores fail to initialize.
    pub fn open(root: &Path) -> Option<Self> {
        let odb = GitOdb::open(root)?;
        let common_dir = odb.git_common_dir();

        let soll_dir = common_dir.join("soll");
        let manifests_dir = soll_dir.join("manifests");
        let packs_dir = soll_dir.join("packs");

        std::fs::create_dir_all(&manifests_dir).ok()?;
        std::fs::create_dir_all(&packs_dir).ok()?;

        let blob_store = BlobStore::open(soll_dir.join("blobs"))?;

        // Resolve the per-worktree git directory for index file access.
        let git_dir = resolve_git_dir(root)?;

        Some(GitCache {
            blob_store,
            manifests_dir,
            packs_dir,
            odb,
            git_dir,
        })
    }

    /// Resolve the best available manifest for the current HEAD.
    ///
    /// Performs a two-phase lookup:
    ///
    /// 1. **Exact hit** — if a manifest exists for the current HEAD commit and its
    ///    schema version, collector fingerprint, and config hash all match, it is
    ///    returned with `changed_since: None` (every file can be trusted from tier-1).
    /// 2. **Ancestor walk** — walks up to `max_depth` first-parent ancestors looking
    ///    for a matching manifest. When found, `changed_since` contains the list of
    ///    file paths that changed between that ancestor and HEAD, so the caller knows
    ///    which entries need content-addressed verification.
    ///
    /// Returns `None` when no usable manifest is found within the walk depth.
    pub fn resolve_manifest(
        &self,
        max_depth: u32,
        schema_version: u32,
        collector_fingerprint: &[u8; 8],
        config_hash: u64,
    ) -> Option<ResolvedManifest> {
        let head = self.odb.resolve_ref("HEAD")?;

        // Phase 1: exact hit at HEAD.
        if let Some(manifest) = read_manifest(&self.manifests_dir, &head) {
            if manifest.schema_version == schema_version
                && manifest.collector_fingerprint == *collector_fingerprint
                && manifest.config_hash == config_hash
            {
                return Some(ResolvedManifest {
                    commit: head,
                    changed_since: None,
                    entries: manifest.entries,
                    collector_fingerprint: manifest.collector_fingerprint,
                    config_hash: manifest.config_hash,
                    resolutions: manifest.resolutions,
                    graph_bytes: manifest.graph_bytes,
                    extension_index: manifest.extension_index,
                    topology_bytes: manifest.topology_bytes,
                    interner_strings: manifest.interner_strings,
                    resolution_stamp: manifest.resolution_stamp,
                });
            }
        }

        // Phase 2: walk ancestors.
        let ancestors = self.odb.walk_ancestors(&head, max_depth);
        for ancestor in &ancestors {
            if let Some(manifest) = read_manifest(&self.manifests_dir, ancestor) {
                if manifest.schema_version == schema_version
                    && manifest.collector_fingerprint == *collector_fingerprint
                    && manifest.config_hash == config_hash
                {
                    let changed = self.odb.diff_tree_paths(ancestor, &head)?;
                    return Some(ResolvedManifest {
                        commit: *ancestor,
                        changed_since: Some(changed),
                        entries: manifest.entries,
                        collector_fingerprint: manifest.collector_fingerprint,
                        config_hash: manifest.config_hash,
                        resolutions: manifest.resolutions,
                        graph_bytes: manifest.graph_bytes,
                        extension_index: manifest.extension_index,
                        topology_bytes: manifest.topology_bytes,
                        interner_strings: manifest.interner_strings,
                        resolution_stamp: manifest.resolution_stamp,
                    });
                }
            }
        }

        None
    }

    /// Write a manifest for the current HEAD commit.
    ///
    /// Entries are sorted by path, resolutions by key and the extension index
    /// by entry before writing to ensure deterministic serialization. The
    /// manifest is tagged with the current schema version and the provided
    /// collector fingerprint.
    ///
    /// Context-dependent caches (resolution, graph, extension index, topology,
    /// interner) are embedded alongside the file entries so all cache data for
    /// a commit travels together in a single artifact.
    ///
    /// # Errors
    ///
    /// Returns an error string if HEAD cannot be resolved or the manifest
    /// cannot be written to disk.
    pub fn write_manifest(
        &self,
        entries: &[(String, [u8; 8])],
        collector_fingerprint: &[u8; 8],
        data: ManifestWriteData,
    ) -> Result<(), String> {
        let head = self
            .odb
            .resolve_ref("HEAD")
            .ok_or_else(|| "cannot resolve HEAD".to_string())?;

        let mut sorted_entries: Vec<(String, [u8; 8])> = entries.to_vec();
        sorted_entries.sort_by(|a, b| a.0.cmp(&b.0));

        let manifest = Manifest {
            schema_version: CACHE_SCHEMA_VERSION,
            collector_fingerprint: *collector_fingerprint,
            config_hash: data.config_hash,
            entries: sorted_entries,
            resolutions: data.resolutions.map(|mut resolutions| {
                resolutions.sort_by(|a, b| a.key.cmp(&b.key));
                resolutions
            }),
            graph_bytes: data.graph_bytes,
            extension_index: data.extension_index.map(|mut index| {
                index.sort();
                index
            }),
            topology_bytes: data.topology_bytes,
            interner_strings: data.interner_strings,
            resolution_stamp: data.resolution_stamp,
        };

        write_manifest(&self.manifests_dir, &head, &manifest)
    }

    /// Check whether the git working tree is clean (index matches HEAD).
    ///
    /// Compares every entry in the git index against the tree recorded in
    /// HEAD. Returns `true` only when:
    ///
    /// - Every index entry's OID matches the corresponding tree entry's OID
    /// - The number of index entries equals the number of tree entries
    ///
    /// This is a fast, read-only check that avoids `stat(2)` syscalls. It
    /// detects staged changes (the kind `git diff --cached` would show) but
    /// not unstaged modifications in the working directory.
    pub fn is_tree_clean(&self) -> bool {
        let index_path = self.git_dir.join("index");
        let Ok(index_data) = std::fs::read(&index_path) else {
            return false;
        };

        let Some(index) = GitIndex::parse(&index_data) else {
            return false;
        };

        self.is_tree_clean_for(&index)
    }

    /// Like [`is_tree_clean`](Self::is_tree_clean) for an index the caller already parsed.
    ///
    /// When the index carries a valid cache tree, comparing its root OID with
    /// the tree of HEAD decides the question without walking HEAD's trees.
    /// Without a usable cache tree, every index entry is compared with the
    /// flattened HEAD tree.
    pub fn is_tree_clean_for(&self, index: &GitIndex) -> bool {
        let Some(head) = self.odb.resolve_ref("HEAD") else {
            return false;
        };

        if let Some(root) = index.cache_tree_root() {
            if self.odb.commit_tree_oid(&head) == Some(root) {
                return true;
            }
        }

        let Some(tree_oids) = self.odb.collect_tree_oids(&head) else {
            return false;
        };

        let entries = index.entries();
        if entries.len() != tree_oids.len() {
            return false;
        }

        for entry in entries {
            let path = match std::str::from_utf8(entry.path.as_slice()) {
                Ok(p) => p,
                Err(_) => return false,
            };
            match tree_oids.get(path) {
                Some(tree_oid) if *tree_oid == entry.oid => {}
                _ => return false,
            }
        }

        true
    }

    pub fn index_paths_differing_from_head(&self, index: &GitIndex) -> Option<HashSet<String>> {
        let head = self.odb.resolve_ref("HEAD")?;
        if let Some(root) = index.cache_tree_root() {
            if self.odb.commit_tree_oid(&head) == Some(root) {
                return Some(HashSet::new());
            }
        }
        let tree_oids = self.odb.collect_tree_oids(&head)?;
        let mut differing = HashSet::new();
        let mut indexed: HashSet<String> = HashSet::with_capacity(index.len());
        for entry in index.entries() {
            let path = String::from_utf8_lossy(entry.path.as_slice()).into_owned();
            if tree_oids.get(&path) != Some(&entry.oid) {
                differing.insert(path.clone());
            }
            indexed.insert(path);
        }
        differing.extend(tree_oids.into_keys().filter(|path| !indexed.contains(path)));
        Some(differing)
    }

    pub fn racy_record_dir(&self) -> PathBuf {
        self.git_dir.join("soll")
    }

    pub fn working_tree_matches_commit(&self, index: &GitIndex, scan: &WorkingTreeScan) -> bool {
        self.is_tree_clean_for(index) && scan.all_match()
    }

    /// Borrow the inner content-addressed blob store.
    ///
    /// Provides direct access to the LMDB-backed store for callers that need
    /// to perform bulk reads or writes outside the manifest workflow.
    pub fn blob_store(&self) -> &BlobStore {
        &self.blob_store
    }

    /// Borrow the inner git object database handle.
    ///
    /// Useful for callers that need to resolve refs, read objects, or perform
    /// tree diffs beyond what `GitCache` exposes directly.
    pub fn odb(&self) -> &GitOdb {
        &self.odb
    }

    /// Path to the per-commit manifests directory.
    ///
    /// Lives at `<git-common-dir>/soll/manifests/`.
    pub fn manifests_dir(&self) -> &Path {
        &self.manifests_dir
    }

    /// Path to the pack files directory.
    ///
    /// Lives at `<git-common-dir>/soll/packs/`.
    pub fn packs_dir(&self) -> &Path {
        &self.packs_dir
    }

    /// Store an OID snapshot in the worktree-specific git directory.
    ///
    /// The snapshot captures the git index state of a specific worktree so the
    /// next run can build a [`CacheValidator`](soll_git_index::CacheValidator)
    /// without re-reading the HEAD tree. The commit that HEAD points to is
    /// stored behind the entries, so that a later run can diff the tree of that
    /// commit against its own HEAD. Callers must store a snapshot only when the
    /// index equals the tree of HEAD.
    ///
    /// Written atomically (temp + rename) to `<git-dir>/soll/oid-snapshot.bin`.
    /// The parent `soll/` directory is created if it does not exist.
    ///
    /// Binary format: `[4-byte count LE] [per entry: 2-byte path_len LE, path bytes, 20-byte OID] [20-byte HEAD commit, 4-byte "HEAD"]`
    pub fn store_oid_snapshot(&self, entries: &[(&str, &[u8; 20])]) {
        let dir = self.git_dir.join("soll");
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }

        let final_path = dir.join("oid-snapshot.bin");
        let tmp_path = dir.join("oid-snapshot.bin.tmp");

        let Some(head) = self.odb.resolve_ref("HEAD") else {
            return;
        };
        let mut encoded = encode_oid_snapshot(entries);
        encoded.extend_from_slice(&head);
        encoded.extend_from_slice(SNAPSHOT_HEAD_MAGIC);

        if std::fs::write(&tmp_path, &encoded).is_ok() {
            let _ = std::fs::rename(&tmp_path, &final_path);
        }
    }

    /// Load an OID snapshot from the worktree-specific git directory.
    ///
    /// Returns `None` when no snapshot file exists (first run) or when the
    /// file is malformed. The snapshot maps workspace-relative paths to their
    /// 20-byte git object IDs as recorded at the last flush.
    pub fn load_oid_snapshot(&self) -> Option<std::collections::HashMap<String, [u8; 20]>> {
        self.load_oid_snapshot_with_head().map(|(map, _)| map)
    }

    pub fn load_oid_snapshot_with_head(&self) -> Option<OidSnapshotWithHead> {
        let path = self.git_dir.join("soll").join("oid-snapshot.bin");
        let data = std::fs::read(&path).ok()?;
        let (map, end) = decode_oid_snapshot(&data)?;
        let trailer = data.get(end..)?;
        if trailer.len() != 24 || &trailer[20..] != SNAPSHOT_HEAD_MAGIC {
            return None;
        }
        let mut head = [0u8; 20];
        head.copy_from_slice(&trailer[..20]);
        Some((map, head))
    }
}

/// Implement `BlobCache` for `GitCache` by delegating to the inner blob store.
///
/// This allows `GitCache` to be used as a drop-in `BlobCache` wherever the
/// trait is expected, without forcing callers to unwrap the inner store.
impl BlobCache for GitCache {
    /// Delegate content-hash lookup to the inner [`BlobStore`].
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact> {
        self.blob_store.get(content_hash)
    }

    /// Delegate buffered write to the inner [`BlobStore`].
    fn put(&self, fact: &CachedFileFact) {
        self.blob_store.put(fact);
    }

    /// Delegate flush to the inner [`BlobStore`].
    fn flush(&self) -> Result<(), String> {
        self.blob_store.flush()
    }
}

pub type OidSnapshotWithHead = (std::collections::HashMap<String, [u8; 20]>, [u8; 20]);

const SNAPSHOT_HEAD_MAGIC: &[u8; 4] = b"HEAD";

/// Encodes OID snapshot entries into a compact binary format.
///
/// Format: `[4-byte count LE] [per entry: 2-byte path_len LE, path bytes, 20-byte OID]`
///
/// This is the same format used by `FlatFileCache::encode_oid_snapshot`.
fn encode_oid_snapshot(entries: &[(&str, &[u8; 20])]) -> Vec<u8> {
    let count = entries.len() as u32;
    let total = 4 + entries.iter().map(|(p, _)| 2 + p.len() + 20).sum::<usize>();
    let mut buf = Vec::with_capacity(total);
    buf.extend_from_slice(&count.to_le_bytes());
    for (path, oid) in entries {
        let path_bytes = path.as_bytes();
        buf.extend_from_slice(&(path_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(path_bytes);
        buf.extend_from_slice(*oid);
    }
    buf
}

/// Decodes OID snapshot entries from the compact binary format.
///
/// Returns `None` if the bytes are too short or malformed. On success returns
/// a `HashMap` mapping path strings to 20-byte OIDs and the offset after the
/// last entry.
fn decode_oid_snapshot(
    data: &[u8],
) -> Option<(std::collections::HashMap<String, [u8; 20]>, usize)> {
    if data.len() < 4 {
        return None;
    }
    let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let mut map = std::collections::HashMap::with_capacity(count);
    let mut pos = 4;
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
    Some((map, pos))
}

/// Resolve the per-worktree git directory for a repository root.
///
/// For a normal repository this is `<root>/.git`. For a linked worktree, the
/// `.git` file contains `gitdir: <path>` which points to the worktree-private
/// directory under `.git/worktrees/<name>`.
///
/// Returns `None` if `<root>/.git` does not exist or is malformed.
fn resolve_git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        Some(dot_git)
    } else if dot_git.is_file() {
        let content = std::fs::read_to_string(&dot_git).ok()?;
        let gitdir_path = content.strip_prefix("gitdir: ")?.trim();
        let path = Path::new(gitdir_path);
        if path.is_absolute() {
            Some(path.to_path_buf())
        } else {
            Some(root.join(path))
        }
    } else {
        None
    }
}
