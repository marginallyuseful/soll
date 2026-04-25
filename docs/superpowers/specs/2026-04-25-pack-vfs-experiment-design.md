# Pack VFS Experiment

**Date:** 2026-04-25
**Status:** Approved
**Type:** Experiment (hypothesis validation)

## Hypothesis

Parsing is I/O-bound with O(n) where n is the number of files. Each file
costs ~4 syscalls (open, fstat, read, close). For a 70K-file repo, that is
~280K scattered syscalls. Reading file content from git pack files instead
of from the working tree reduces n to a handful of mmap faults on
pre-loaded pack data, trading syscall overhead for in-memory zlib
decompression and delta resolution.

## Target workloads

Both cold-cache (CI first run / fresh clone) and incremental (local dev
with warm soll cache). Cold cache is the primary benchmark target because
the existing three-tier cache already eliminates most disk reads on warm
runs.

## Approach

**Lazy per-file pack reads via a new `Vfs` implementation (`GitPackVfs`).**

The existing `Vfs` trait is the injection point. A new `GitPackVfs` struct
reads blob content from git pack files (already mmap'd by `GitOdb`) for
tracked files whose OID is known, and falls back to `OsFs` for untracked
or dirty files. The rest of the pipeline (facts extraction, parser, graph
engine) is unchanged — they receive a different `&dyn Vfs` and nothing
else changes.

Wire the new VFS into the CLI behind a hidden `--experimental-pack-reads`
flag. Benchmark with and without the flag to measure the impact.

## Design

### 1. `GitPackVfs` structure

Lives in `crates/discovery/src/pack_vfs.rs`. Discovery already depends on
`core` (for `Vfs`) and `git-index`. Add a `git-odb` dependency.

```rust
/// VFS that reads blob content from git pack files via mmap'd object database.
///
/// For tracked files whose OID is known, reads directly from pack files
/// (no open/stat/read/close syscall per file). Falls back to `OsFs` for
/// paths not in the OID map (untracked or dirty files).
pub struct GitPackVfs {
    /// Git object database handle (packs mmap'd at construction time).
    odb: GitOdb,
    /// Root-relative path (forward-slash) -> 20-byte blob OID.
    oid_map: HashMap<String, [u8; 20]>,
    /// Workspace root for converting absolute paths to root-relative.
    root: PathBuf,
    /// Fallback for untracked/dirty/missing paths.
    fallback: OsFs,
}
```

Keyed by root-relative paths (forward-slash separated, matching the
project convention). `Vfs` methods receive absolute paths — strip the root
prefix at lookup time.

### 2. Construction

Two construction paths:

**Cold-cache mode (`from_head`):** Build the OID map from HEAD's commit
tree via `GitOdb::collect_tree_oids`. All tracked files at HEAD are
readable from packs. Untracked files fall back to `OsFs`. Best for CI /
fresh clones where the working tree matches HEAD.

```rust
pub fn from_head(root: &Path) -> Option<Self> {
    let odb = GitOdb::open(root)?;
    let head_oid = odb.resolve_ref("HEAD")?;
    let oid_map = odb.collect_tree_oids(&head_oid)?;
    Some(Self { odb, oid_map, root: root.to_path_buf(), fallback: OsFs })
}
```

**Incremental mode (`from_index`):** Build the OID map from git index
entries, excluding dirty files via stat comparison. The stat pass is O(n)
`lstat` calls but much cheaper than O(n) open+read+close. This path is
secondary — only refine if cold-cache numbers are promising.

```rust
pub fn from_index(root: &Path, index: &GitIndex) -> Option<Self> {
    let odb = GitOdb::open(root)?;
    let mut oid_map = HashMap::new();
    for entry in index.entries() {
        let abs = root.join(entry.path_str());
        if let Ok(meta) = std::fs::metadata(&abs) {
            if entry.stat.matches(&meta) {
                oid_map.insert(entry.path_str().to_owned(), entry.oid);
            }
        }
    }
    Some(Self { odb, oid_map, root: root.to_path_buf(), fallback: OsFs })
}
```

### 3. `Vfs` implementation

```rust
impl Vfs for GitPackVfs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        if let Some(rel) = self.to_relative(path) {
            if let Some(oid) = self.oid_map.get(rel.as_str()) {
                if let Some(obj) = self.odb.read_object(oid) {
                    return String::from_utf8(obj.data)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e));
                }
            }
        }
        self.fallback.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if let Some(rel) = self.to_relative(path) {
            if let Some(oid) = self.oid_map.get(rel.as_str()) {
                if let Some(obj) = self.odb.read_object(oid) {
                    return Ok(obj.data);
                }
            }
        }
        self.fallback.read(path)
    }

    // Metadata-only operations delegate to OsFs — single syscalls,
    // packs don't help here.
    fn is_file(&self, path: &Path) -> bool { self.fallback.is_file(path) }
    fn is_dir(&self, path: &Path) -> bool { self.fallback.is_dir(path) }
    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.fallback.read_dir(dir)
    }
    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.fallback.file_size(path)
    }
}
```

**Design decisions:**

- `read_to_string` / `read`: Pack-first, disk-fallback. The hot path.
- `is_file`, `is_dir`, `read_dir`, `file_size`: Delegate to `OsFs`. Single
  syscalls, and `file_size` is mostly bypassed by the `index_sizes`
  optimization already in the pipeline.
- `read_prefix`: Inherits default impl (calls `read_to_string` + truncate).
  Decompresses the full blob even for prefix-only reads — acceptable since
  oversized files are rare.
- `GitOdb::read_object` returns `GitObject { data: Vec<u8> }` — one
  allocation per read, comparable to `std::fs::read_to_string`.

### 4. CLI wiring

Add a hidden `--experimental-pack-reads` flag to CLI commands that exercise
the facts pipeline (`affected`, `graph`, `inspect`).

```rust
#[arg(long, hide = true)]
experimental_pack_reads: bool,
```

At VFS construction time:

```rust
let vfs: Box<dyn Vfs> = if args.experimental_pack_reads {
    match GitPackVfs::from_head(&root) {
        Some(pv) => Box::new(pv),
        None => Box::new(OsFs), // graceful fallback
    }
} else {
    Box::new(OsFs)
};
```

Falls back silently if the ODB cannot be opened (not a git repo, shallow
clone without packs, etc.). No changes to the facts pipeline, parser, or
graph engine.

### 5. Benchmarking strategy

**What to measure:**

- Wall-clock time for `soll affected` with cold soll cache.
- `parse_parallel_ms` from `CollectFactsTiming` (isolates the I/O phase).
- Tier statistics (should be all tier-3 misses on cold cache — confirms
  measurement validity).

**Protocol:**

- Target a real repo with 10K+ files.
- Delete soll cache between runs to force cold-cache behavior.
- Run each variant 3-5 times, take median.
- Measure both cold filesystem cache (first run after clone) and warm
  filesystem cache (subsequent runs) — the delta between them reveals
  how much of the cost is I/O vs CPU.

**Confirmation criteria:**

- `parse_parallel_ms` drops >15% with pack reads on cold soll cache.
- The improvement is larger with cold filesystem cache than warm (confirms
  I/O was the bottleneck, not CPU).

**Rejection criteria:**

- No significant difference, or pack reads are slower (zlib + delta
  overhead exceeds syscall savings).
- Improvement is similar cold vs warm filesystem cache (suggests
  CPU-bound, not I/O-bound).

## Out of scope

- Incremental (dirty file) benchmarking — defer to after cold-cache
  validation.
- Shallow clones / partial clones — no pack data available, `OsFs`
  fallback is correct.
- Submodules — nested repos have their own ODB, orthogonal concern.
- Bulk pre-read / sorted-offset optimizations — potential follow-ups if
  lazy reads show promise.

## Risks

- **Zlib overhead may negate syscall savings.** Every blob in a pack is
  zlib-compressed. Delta chains add further CPU work. If the repo is
  on a fast SSD, decompression may cost more than the I/O it saves.
- **`GitOdb::read_object` is not thread-safe.** It takes `&self` but
  pack reads involve seeking through mmap'd data. Verify that concurrent
  rayon tasks can safely call `read_object` on a shared `&GitOdb`, or
  wrap in a per-thread clone strategy.
- **Memory pressure.** `collect_tree_oids` for a 70K-file repo produces
  a ~3MB HashMap (path strings + 20-byte OIDs). Negligible.
