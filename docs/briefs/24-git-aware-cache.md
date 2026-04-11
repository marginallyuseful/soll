# 24: Git-Aware Cache

## Problem

FileScope's current cache (`FlatFileCache` in `.filescope/cache.bin`) is a single flat file local to one worktree. This causes two pain points:

1. **Cold-start latency** — fresh worktrees and CI clones have no cache, requiring a full parse of every file.
2. **No cache sharing** — multiple worktrees on the same machine, CI runners, and (eventually) remote developers cannot benefit from each other's cached work.

## Design

### Storage location

The cache moves from `.filescope/cache.bin` (inside the worktree) to `.git/filescope/` (shared across worktrees). The path is resolved in-process by reading the `.git` entry in the worktree root: if it's a directory, it's the git dir; if it's a file, it contains `gitdir: <path>` pointing to `.git/worktrees/<name>`, and the common dir is its grandparent. No git subprocesses — all git operations (commit walk, tree diff, dirty check) use `git-odb` and `git-index` crates to read git objects and index entries directly.

An optional external location supports CI and (future) remote scenarios. The pack format (Section 5) is the transport unit for external cache exchange.

### On-disk layout

```
.git/filescope/
  blobs.redb                          # content-addressed fact store
  manifests/<commit-sha>.manifest     # per-commit path -> content_hash maps
  packs/<commit-sha>.pack             # self-contained bundles for CI transfer
  meta.json                           # schema version, GC watermarks, config
```

### Data model

#### Blob store (`blobs.redb`)

Single redb database with one table:

| Table | Key | Value |
|-------|-----|-------|
| `facts` | `[u8; 8]` (content_hash) | `Vec<u8>` (postcard-serialized `CachedFileFact`) |

Content-addressing means identical files across any branch/commit are stored exactly once. Dirty/untracked file facts also go here — they're content-addressed, so they're correct regardless of commit context, and are cleaned up by GC when unreferenced.

#### Manifest

A manifest is a sorted list of `(path, content_hash)` pairs — one per file known at that commit. Serialized with postcard, compressed with zstd.

```rust
struct Manifest {
    /// Schema version for forward compatibility.
    schema_version: u32,
    /// Collector fingerprint — manifests with mismatched fingerprints are ignored.
    collector_fingerprint: [u8; 8],
    /// Sorted entries: (root-relative path, content_hash).
    entries: Vec<(String, [u8; 8])>,
}
```

Estimated size: 70K files x ~80 bytes/entry = ~5.6MB uncompressed, ~500KB-1MB zstd-compressed.

#### Manifest write policy

Manifests cover only git-tracked files. Untracked files are excluded from manifests but still benefit from the content-addressed blob store (their facts are stored by content_hash and retrieved on subsequent runs if the content matches).

A manifest is written when the tracked tree is clean: no staged or unstaged modifications to tracked files. The dirty check compares git index entries (OIDs from `git-index`) against the HEAD tree (OIDs from `git-odb`) — if they match, the tracked tree is clean. This preserves the invariant that a commit-keyed manifest is a pure function of the commit's tracked content. Dirty runs still flush blobs to the store (content-addressed, always safe) but produce no manifest.

### Cache lookup flow

#### Phase 1: Find the best manifest

1. Resolve HEAD commit SHA by reading `.git/HEAD` (or the worktree-specific HEAD) and dereferencing any symbolic ref.
2. Check if `manifests/<HEAD>.manifest` exists. If so, exact hit.
3. Otherwise walk commit ancestry in-process: read commit objects from the git object database (`git-odb`), follow parent links up to N commits.
4. For each ancestor, check if a manifest file exists. First hit = baseline.
5. If no manifest found within N commits (default 100, configurable via `FILESCOPE_CACHE_DEPTH` env var or `.git/filescope/config`), proceed with cold start.

The commit walk reads small commit objects (~200 bytes each) sequentially from disk — cheap, ~1ms for 100 commits.

#### Phase 2: Resolve facts from manifest + blob store

For each discovered file in the current working tree:

1. Look up path in the manifest to get `content_hash`.
2. Look up `content_hash` in `blobs.redb` to get `CachedFileFact`.
3. Validate freshness:
   - **Tier 1 (exact manifest hit, git index OID+stat unchanged):** Trust without reading file.
   - **Tier 2 (ancestor manifest):** Diff the tree objects between the manifest's commit and HEAD in-process via `git-odb` (read both commit's tree, recurse into subtrees, collect paths where tree entries differ). Files NOT in the diff use tier-1. Files IN the diff are read and content-hashed against the manifest entry.
   - **Miss:** Parse the file, store new blob.
4. Files not in the manifest (new files) are parsed and stored.

The in-process tree diff is the key optimization: reading tree objects from the git object database (cheap — tree objects are small) reduces potentially 70K file reads to just the changed files.

#### Phase 3: Flush

All newly-parsed facts are written to `blobs.redb`. If the tree is clean, a manifest is written for HEAD.

### Cache write flow

#### Blob flush (always)

1. Collect all newly-parsed `CachedFileFact` entries.
2. Open redb write transaction.
3. Insert `content_hash -> postcard bytes` for each (skip existing — idempotent).
4. Commit transaction.

#### Manifest write (clean tree only)

1. Build manifest from the complete `FactsMap` (cached hits + new parses).
2. Serialize with postcard, compress with zstd.
3. Write to `manifests/<HEAD>.manifest.tmp`.
4. Atomic rename to `manifests/<HEAD>.manifest`.

Every manifest is self-contained: it alone plus the blob store can reconstruct the full cache for that commit.

### Worktree sharing

All worktrees for the same repo share the same `.git` directory. By locating the cache at `<git-common-dir>/filescope/`, worktree sharing is automatic:

- Main worktree writes manifests and blobs.
- Feature worktree reads the same manifests and blobs — zero configuration, zero copying.
- A new worktree immediately benefits from the main worktree's most recent manifest.

Concurrent access: redb supports single-writer / multi-reader. Writes serialize on redb's write lock (millisecond wait). Manifest writes are atomic (rename). No special locking needed.

### CI transfer (pack format)

A pack is a self-contained single-file bundle:

```
[8 magic: "FSCPACK\0"]
[4 version: u32 LE]
[postcard + zstd compressed payload:]
  Pack {
    manifest: Manifest,
    blobs: Vec<([u8; 8], Vec<u8>)>,
  }
```

CLI commands:

```bash
# Full pack
filescope cache export --commit HEAD --output cache.pack

# Thin pack (only blobs new since base commit)
filescope cache export --commit HEAD --base <prev-commit> --output cache.pack

# Import
filescope cache import cache.pack
```

Thin packs compare current vs base manifest and include only blobs whose content_hash appears in the current but not the base. The manifest itself is always included in full (it's small).

CI workflow:
1. Download pack from artifact store (keyed by parent commit or branch).
2. `filescope cache import cache.pack`
3. Run filescope (incremental rebuild from imported baseline).
4. `filescope cache export --commit HEAD --base <imported-commit> --output cache.pack`
5. Upload pack.

The pack format is also the natural transport unit for a future remote cache service (phase C).

### Garbage collection

#### Automatic: age-based manifest pruning

Piggybacks on every manifest write (near-zero cost):

1. Scan `manifests/` directory.
2. Delete manifests and packs with mtime older than 30 days (configurable via `FILESCOPE_CACHE_TTL_DAYS`).
3. No blob pruning here — too expensive.

#### Manual: full reachability GC

```bash
filescope cache gc [--dry-run]
```

1. Enumerate all live manifests.
2. Build union set of all referenced content_hashes.
3. Scan `blobs.redb` keys.
4. Delete unreferenced blobs.
5. Report blobs deleted and space reclaimed.

#### Size reporting

```bash
filescope cache info
```

Reports: manifest count/size, blob count/size, pack count/size, estimated reclaimable space.

### API changes

#### New trait surface

```rust
pub trait FactsCache: Send + Sync {
    /// Look up a cached fact by content hash.
    fn get(&self, content_hash: &[u8; 8]) -> Option<CachedFileFact>;

    /// Buffer a fact for writing.
    fn put(&self, fact: CachedFileFact);

    /// Flush buffered blobs to the store.
    fn flush_blobs(&self) -> Result<()>;
}

pub trait ManifestStore: Send + Sync {
    /// Find the best manifest for HEAD by walking commit ancestry.
    fn resolve_manifest(&self, head: &str, max_depth: u32) -> Result<Option<ResolvedManifest>>;

    /// Write a manifest for the given commit.
    fn write_manifest(&self, commit: &str, entries: &[(String, [u8; 8])]) -> Result<()>;

    /// Import a pack file.
    fn import_pack(&self, pack: &Path) -> Result<()>;

    /// Export a pack, optionally thin against a base.
    fn export_pack(&self, commit: &str, base: Option<&str>, output: &Path) -> Result<()>;
}

pub struct ResolvedManifest {
    /// The commit this manifest was written for.
    pub commit: String,
    /// Files changed between manifest commit and HEAD.
    /// None if exact hit (use tier-1 for everything).
    pub changed_since: Option<Vec<String>>,
    /// Path -> content_hash entries.
    pub entries: HashMap<String, [u8; 8]>,
}
```

The old `get_by_path` / `get_by_content` two-tier lookup collapses. The manifest provides path -> content_hash mapping; the blob store provides content_hash -> fact. Tier-1/tier-2 decisions are orchestrated by the caller using `ResolvedManifest.changed_since`.

#### Crate boundaries

- **`store`** — gains `ManifestStore`, redb backend, pack format. `FlatFileCache` and `MemoryFactsCache` removed.
- **`discovery`** — unchanged.
- **`graph`** — `FactsPipelineBuilder` takes new `FactsCache` + `ResolvedManifest`.
- **`cli`** — resolves `.git/filescope/` by parsing the `.git` entry in-process (directory = git dir; file = follow `gitdir:` pointer to common dir). New subcommands: `cache export`, `cache import`, `cache gc`, `cache info`.

### No migration

There are no outside users. The old `FlatFileCache` and `.filescope/cache.bin` are removed entirely.

## Testing strategy

### Unit tests (store crate)

- Blob store: put/get round-trip, duplicate insert idempotent, missing key returns None.
- Manifest: serialize/deserialize round-trip, schema version mismatch rejected, collector fingerprint mismatch rejected.
- Pack format: export full pack -> import into empty store -> all blobs + manifest present. Export thin pack with base -> only delta blobs included.
- GC: create manifests + blobs, delete some manifests, run GC -> unreferenced blobs removed. Age-based pruning with mock mtimes.

### Integration tests (store + git)

- Manifest resolution with commit walk: git repo with 5 commits, manifest at commit 2, resolve from commit 5 -> finds commit 2, returns correct `changed_since`.
- Exact hit: manifest for HEAD -> `changed_since` is None.
- Depth limit: manifest beyond max depth -> returns None.
- Worktree sharing: write manifest from main worktree, read from feature worktree.

### End-to-end tests (CLI)

- Full cycle: run filescope, commit, modify, run again -> ancestor manifest found, incremental rebuild.
- CI workflow: export pack, wipe store, import pack, run -> same results.
- Dirty tree: modify without committing -> blobs written, no manifest.
