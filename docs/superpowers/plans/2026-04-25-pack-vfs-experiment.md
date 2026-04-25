# Pack VFS Experiment Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a `GitPackVfs` that reads file content from git pack files instead of from disk, wire it behind an experimental CLI flag, and benchmark to validate the I/O hypothesis.

**Architecture:** New `GitPackVfs` struct in `crates/discovery/src/pack_vfs.rs` implements the `Vfs` trait. Reads blob content from the already-mmap'd git object database for tracked files, falls back to `OsFs` for untracked/dirty files. CLI commands gain a hidden `--experimental-pack-reads` flag to opt in.

**Tech Stack:** Rust, soll-git-odb (pack reads), soll-core (Vfs trait), clap (CLI flag), tempfile (tests)

---

### Task 1: Create `GitPackVfs` struct and `from_head` constructor

**Files:**
- Create: `crates/discovery/src/pack_vfs.rs`
- Modify: `crates/discovery/src/lib.rs`
- Test: `crates/discovery/tests/pack_vfs_tests.rs`

- [ ] **Step 1: Write the failing integration test**

Create the test file with a helper that sets up a real git repo in a tempdir:

```rust
// crates/discovery/tests/pack_vfs_tests.rs
use std::path::Path;
use std::process::Command;

use soll_core::vfs::Vfs;
use soll_discovery::pack_vfs::GitPackVfs;
use tempfile::TempDir;

/// Run a git command in the given directory, panicking on failure.
fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@test.com")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@test.com")
        .output()
        .expect("git failed to start");
    assert!(
        output.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Create a git repo with two committed files for testing.
fn setup_repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    git(dir.path(), &["init"]);
    std::fs::write(dir.path().join("hello.ts"), "export const x = 1;\n").unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(
        dir.path().join("src/lib.ts"),
        "import { x } from '../hello';\n",
    )
    .unwrap();
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-m", "initial"]);
    dir
}

#[test]
fn from_head_succeeds_for_git_repo() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path());
    assert!(vfs.is_some(), "from_head should return Some for a git repo");
}

#[test]
fn from_head_returns_none_for_non_repo() {
    let dir = TempDir::new().unwrap();
    assert!(
        GitPackVfs::from_head(dir.path()).is_none(),
        "from_head should return None for a non-git directory"
    );
}
```

- [ ] **Step 2: Run the test to verify it fails**

Run: `cargo xtask verify --filter pack_vfs`
Expected: compilation error — `pack_vfs` module does not exist.

- [ ] **Step 3: Create `pack_vfs.rs` with struct and constructor**

```rust
// crates/discovery/src/pack_vfs.rs

//! Git pack-backed virtual filesystem for reduced syscall overhead.
//!
//! [`GitPackVfs`] implements the [`Vfs`] trait by reading blob content from
//! the git object database (typically mmap'd pack files) instead of from
//! the working tree. This trades per-file open/stat/read/close syscalls
//! for in-memory zlib decompression and pack index lookups.
//!
//! Use [`GitPackVfs::from_head`] to construct an instance that reads all
//! tracked files at HEAD from the object database. Files not in the OID
//! map (untracked, dirty, or missing from packs) fall back to [`OsFs`].

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use soll_core::vfs::{OsFs, Vfs};
use soll_git_odb::{GitOdb, ObjectKind};

/// VFS that reads blob content from git pack files via mmap'd object database.
///
/// For tracked files whose OID is known, reads directly from pack files
/// (no open/stat/read/close syscall per file). Falls back to [`OsFs`] for
/// paths not in the OID map (untracked or dirty files).
///
/// # Thread safety
///
/// `GitOdb` is implicitly `Send + Sync` — its pack data is memory-mapped
/// and all reads are stateless. Concurrent `read_to_string` calls from
/// rayon worker threads are safe.
pub struct GitPackVfs {
    /// Git object database handle (packs mmap'd at construction time).
    odb: GitOdb,
    /// Root-relative path (forward-slash separated) to 20-byte blob OID.
    oid_map: HashMap<String, [u8; 20]>,
    /// Workspace root for converting absolute paths to root-relative.
    root: PathBuf,
    /// Fallback for untracked/dirty/missing paths.
    fallback: OsFs,
}

impl GitPackVfs {
    /// Build a pack VFS from HEAD's commit tree.
    ///
    /// Opens the git object database, resolves HEAD, and walks the tree to
    /// build a map of every tracked file path to its blob OID. Returns
    /// `None` if the repository cannot be opened, HEAD cannot be resolved,
    /// or the tree walk fails.
    ///
    /// Best for cold-cache scenarios (CI, fresh clone) where the working
    /// tree matches HEAD and all files can be served from packs.
    pub fn from_head(root: &Path) -> Option<Self> {
        let odb = GitOdb::open(root)?;
        let head_oid = odb.resolve_ref("HEAD")?;
        let oid_map = odb.collect_tree_oids(&head_oid)?;
        Some(Self {
            odb,
            oid_map,
            root: root.to_path_buf(),
            fallback: OsFs,
        })
    }

    /// Convert an absolute path to a root-relative forward-slash string.
    ///
    /// Returns `None` if the path is not under `self.root`.
    fn to_relative(&self, path: &Path) -> Option<String> {
        let stripped = path.strip_prefix(&self.root).ok()?;
        // `collect_tree_oids` returns forward-slash paths. On Unix,
        // `to_string_lossy` already uses `/`, but replace just in case.
        Some(stripped.to_string_lossy().replace('\\', "/"))
    }
}
```

- [ ] **Step 4: Register the module in `lib.rs`**

Add to `crates/discovery/src/lib.rs` after the existing module declarations:

```rust
pub mod pack_vfs;
```

And add a re-export:

```rust
pub use pack_vfs::GitPackVfs;
```

- [ ] **Step 5: Add a stub `Vfs` implementation so the code compiles**

The test imports `Vfs` but doesn't call any VFS methods yet — however
`GitPackVfs` must implement `Vfs` for the type to be usable. Add a
minimal stub that delegates everything to the fallback:

```rust
impl Vfs for GitPackVfs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        self.fallback.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        self.fallback.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.fallback.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.fallback.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.fallback.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.fallback.file_size(path)
    }
}
```

- [ ] **Step 6: Run the tests to verify they pass**

Run: `cargo xtask verify --filter pack_vfs`
Expected: both tests pass — `from_head_succeeds_for_git_repo` and `from_head_returns_none_for_non_repo`.

- [ ] **Step 7: Format and commit**

```bash
cargo fmt
git add crates/discovery/src/pack_vfs.rs crates/discovery/src/lib.rs crates/discovery/tests/pack_vfs_tests.rs
git commit -m "feat(discovery): scaffold GitPackVfs struct with from_head constructor"
```

---

### Task 2: Implement pack-backed `read_to_string` and `read`

**Files:**
- Modify: `crates/discovery/src/pack_vfs.rs`
- Modify: `crates/discovery/tests/pack_vfs_tests.rs`

- [ ] **Step 1: Write the failing tests**

Add to `crates/discovery/tests/pack_vfs_tests.rs`:

```rust
#[test]
fn read_to_string_returns_committed_content() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let content = vfs.read_to_string(&dir.path().join("hello.ts")).unwrap();
    assert_eq!(content, "export const x = 1;\n");
}

#[test]
fn read_to_string_reads_nested_file() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let content = vfs.read_to_string(&dir.path().join("src/lib.ts")).unwrap();
    assert_eq!(content, "import { x } from '../hello';\n");
}

#[test]
fn read_returns_committed_bytes() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let bytes = vfs.read(&dir.path().join("hello.ts")).unwrap();
    assert_eq!(bytes, b"export const x = 1;\n");
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo xtask verify --filter pack_vfs`
Expected: tests fail — the stub `Vfs` impl reads from the working tree (which happens to have the same content). The tests will actually pass with the stub because the working tree matches HEAD.

To make this a meaningful TDD cycle, modify the test to detect pack reads vs disk reads: after committing, overwrite the working tree file, then verify the VFS still returns the committed (not working tree) content:

Replace `read_to_string_returns_committed_content` with:

```rust
#[test]
fn read_to_string_returns_committed_not_working_tree_content() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // Overwrite the working tree file AFTER constructing the VFS.
    // The VFS should still return the committed content from the ODB,
    // not the modified working tree content.
    std::fs::write(dir.path().join("hello.ts"), "modified!\n").unwrap();

    let content = vfs.read_to_string(&dir.path().join("hello.ts")).unwrap();
    assert_eq!(
        content, "export const x = 1;\n",
        "should read from git ODB, not working tree"
    );
}
```

Run: `cargo xtask verify --filter pack_vfs`
Expected: `read_to_string_returns_committed_not_working_tree_content` FAILS — returns `"modified!\n"`.

- [ ] **Step 3: Implement pack-backed reads**

Replace the `read_to_string` and `read` methods in `crates/discovery/src/pack_vfs.rs`:

```rust
impl Vfs for GitPackVfs {
    fn read_to_string(&self, path: &Path) -> io::Result<String> {
        if let Some(rel) = self.to_relative(path) {
            if let Some(oid) = self.oid_map.get(&rel) {
                if let Some(obj) = self.odb.read_object(oid) {
                    if obj.kind == ObjectKind::Blob {
                        return String::from_utf8(obj.data).map_err(|e| {
                            io::Error::new(io::ErrorKind::InvalidData, e)
                        });
                    }
                }
            }
        }
        self.fallback.read_to_string(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if let Some(rel) = self.to_relative(path) {
            if let Some(oid) = self.oid_map.get(&rel) {
                if let Some(obj) = self.odb.read_object(oid) {
                    if obj.kind == ObjectKind::Blob {
                        return Ok(obj.data);
                    }
                }
            }
        }
        self.fallback.read(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        self.fallback.is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.fallback.is_dir(path)
    }

    fn read_dir(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        self.fallback.read_dir(dir)
    }

    fn file_size(&self, path: &Path) -> io::Result<u64> {
        self.fallback.file_size(path)
    }
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo xtask verify --filter pack_vfs`
Expected: all tests pass. `read_to_string_returns_committed_not_working_tree_content` now passes because the VFS reads from the ODB, not the working tree.

- [ ] **Step 5: Format and commit**

```bash
cargo fmt
git add crates/discovery/src/pack_vfs.rs crates/discovery/tests/pack_vfs_tests.rs
git commit -m "feat(discovery): implement pack-backed read_to_string and read"
```

---

### Task 3: Test fallback and edge case behavior

**Files:**
- Modify: `crates/discovery/tests/pack_vfs_tests.rs`

- [ ] **Step 1: Write edge case tests**

Add to `crates/discovery/tests/pack_vfs_tests.rs`:

```rust
#[test]
fn falls_back_to_disk_for_untracked_file() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // Create an untracked file (not in the git tree).
    std::fs::write(dir.path().join("untracked.ts"), "untracked\n").unwrap();

    let content = vfs.read_to_string(&dir.path().join("untracked.ts")).unwrap();
    assert_eq!(content, "untracked\n", "should fall back to OsFs for untracked files");
}

#[test]
fn returns_io_error_for_missing_file() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let result = vfs.read_to_string(&dir.path().join("does-not-exist.ts"));
    assert!(result.is_err(), "should return error for file that doesn't exist anywhere");
}

#[test]
fn is_file_delegates_to_os() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    assert!(vfs.is_file(&dir.path().join("hello.ts")));
    assert!(!vfs.is_file(&dir.path().join("nonexistent.ts")));
}

#[test]
fn file_size_delegates_to_os() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    let size = vfs.file_size(&dir.path().join("hello.ts")).unwrap();
    assert_eq!(size, 20, "export const x = 1;\\n is 20 bytes");
}

#[test]
fn path_outside_root_falls_back() {
    let dir = setup_repo();
    let vfs = GitPackVfs::from_head(dir.path()).unwrap();

    // A path outside the repo root should fall through to OsFs.
    let result = vfs.read_to_string(Path::new("/tmp/definitely-not-here.ts"));
    assert!(result.is_err());
}
```

- [ ] **Step 2: Run tests to verify they pass**

Run: `cargo xtask verify --filter pack_vfs`
Expected: all tests pass — the fallback behavior and metadata delegation are handled by the existing implementation.

- [ ] **Step 3: Commit**

```bash
git add crates/discovery/tests/pack_vfs_tests.rs
git commit -m "test(discovery): edge case coverage for GitPackVfs fallback behavior"
```

---

### Task 4: Wire `--experimental-pack-reads` flag into CLI

**Files:**
- Modify: `crates/cli/src/main.rs`

- [ ] **Step 1: Add the flag to `AffectedArgs`**

In `crates/cli/src/main.rs`, add to the `AffectedArgs` struct (after the `core_only` field at line 288):

```rust
    /// [Experimental] Read source files from git pack files instead of disk.
    ///
    /// Trades per-file open/stat/read/close syscalls for in-memory zlib
    /// decompression from mmap'd pack data. Hidden flag for benchmarking.
    #[arg(long, hide = true)]
    experimental_pack_reads: bool,
```

- [ ] **Step 2: Add the flag to `InspectArgs`**

In the same file, add to the `InspectArgs` struct (after the `include` field):

```rust
    /// [Experimental] Read source files from git pack files instead of disk.
    #[arg(long, hide = true)]
    experimental_pack_reads: bool,
```

- [ ] **Step 3: Wire the flag in the `affected` command**

In the `run_affected` function (around line 472-484), replace the `GraphBuildOptions` construction. Change this section:

```rust
    let git_cache = open_git_cache(&cwd);
    let graph_input = build_graph_with_mode(
        &cwd,
        files_override,
        base_ref,
        mode,
        GraphBuildOptions {
            vfs: &OsFs,
            plugin_registry: &plugin_registry,
            registry_override,
            git_cache,
            config,
        },
    )?;
```

To:

```rust
    let git_cache = open_git_cache(&cwd);
    let pack_vfs = if args.experimental_pack_reads {
        soll_discovery::GitPackVfs::from_head(&cwd)
    } else {
        None
    };
    let vfs: &dyn Vfs = match &pack_vfs {
        Some(pv) => pv,
        None => &OsFs,
    };
    let graph_input = build_graph_with_mode(
        &cwd,
        files_override,
        base_ref,
        mode,
        GraphBuildOptions {
            vfs,
            plugin_registry: &plugin_registry,
            registry_override,
            git_cache,
            config,
        },
    )?;
```

Add the import at the top of the file (near the existing `use soll_core::vfs::OsFs;` line):

```rust
use soll_core::vfs::Vfs;
```

(`Vfs` may already be imported transitively — check before adding. If `Vfs` is not in scope, add it.)

- [ ] **Step 4: Wire the flag in the `inspect` command**

In the `run_inspect` function (around line 1030-1040), apply the same pattern. Replace:

```rust
    let graph_input = build_graph(
        &cwd,
        None,
        None,
        GraphBuildOptions {
            vfs: &OsFs,
            plugin_registry: &plugin_registry,
            registry_override,
            git_cache,
            config,
        },
    )?;
```

With:

```rust
    let pack_vfs = if args.experimental_pack_reads {
        soll_discovery::GitPackVfs::from_head(&cwd)
    } else {
        None
    };
    let vfs: &dyn Vfs = match &pack_vfs {
        Some(pv) => pv,
        None => &OsFs,
    };
    let graph_input = build_graph(
        &cwd,
        None,
        None,
        GraphBuildOptions {
            vfs,
            plugin_registry: &plugin_registry,
            registry_override,
            git_cache,
            config,
        },
    )?;
```

- [ ] **Step 5: Build and verify**

Run: `cargo xtask verify --filter pack_vfs`
Expected: compilation succeeds, all existing tests pass.

Also verify with a quick smoke test:

```bash
cargo run --bin soll -- affected --experimental-pack-reads --no-cache 2>&1 | head -5
```

Expected: same JSON output as without the flag (the pipeline is the same, just the I/O backend differs).

- [ ] **Step 6: Format and commit**

```bash
cargo fmt
git add crates/cli/src/main.rs
git commit -m "feat(cli): add --experimental-pack-reads flag for pack VFS benchmarking"
```

---

### Task 5: Create benchmark script

**Files:**
- Create: `scripts/bench-pack-vfs.ts`

- [ ] **Step 1: Create the benchmark script**

```typescript
// scripts/bench-pack-vfs.ts
//
// Benchmark script comparing OsFs vs GitPackVfs cold-cache performance.
//
// Usage:
//   bun scripts/bench-pack-vfs.ts <repo-root> [--runs N]
//
// Runs `soll affected --no-cache` with and without --experimental-pack-reads,
// capturing the timing output. Deletes the soll cache between runs to force
// cold-cache behavior. Reports median wall-clock and parse_parallel_ms.

import { parseArgs } from "util";
import { execSync, type ExecSyncOptions } from "child_process";
import { existsSync, rmSync } from "fs";
import { join } from "path";

const { values, positionals } = parseArgs({
  args: Bun.argv.slice(2),
  options: {
    runs: { type: "string", default: "5" },
    help: { type: "boolean", default: false },
  },
  allowPositionals: true,
  strict: true,
});

if (values.help || positionals.length === 0) {
  console.log(`Usage: bun scripts/bench-pack-vfs.ts <repo-root> [--runs N]

Benchmarks soll cold-cache performance with and without pack reads.
Deletes the soll cache between each run to force full parsing.`);
  process.exit(0);
}

const repoRoot = positionals[0];
const runs = parseInt(values.runs!, 10);

/** Path to the soll cache directory. */
function cachePath(root: string): string {
  return join(root, ".git", "soll");
}

/** Delete the soll cache to force a cold-cache run. */
function clearCache(root: string): void {
  const p = cachePath(root);
  if (existsSync(p)) {
    rmSync(p, { recursive: true, force: true });
  }
}

interface RunResult {
  wallMs: number;
  parseParallelMs: number | null;
  tier1: number | null;
  tier2: number | null;
  misses: number | null;
}

/** Run soll and extract timing from the profile output. */
function runSoll(root: string, packReads: boolean): RunResult {
  const flag = packReads ? "--experimental-pack-reads" : "";
  const cmd = `cargo run --release --bin soll -- affected --no-cache ${flag} 2>&1`;
  const opts: ExecSyncOptions = { cwd: root, encoding: "utf-8", maxBuffer: 50 * 1024 * 1024 };

  const start = performance.now();
  const output = execSync(cmd, opts) as unknown as string;
  const wallMs = performance.now() - start;

  // Try to extract timing from JSON output.
  let parseParallelMs: number | null = null;
  let tier1: number | null = null;
  let tier2: number | null = null;
  let misses: number | null = null;
  try {
    const json = JSON.parse(output);
    const timing = json.timing;
    if (timing) {
      parseParallelMs = timing.parse_parallel_ms ?? null;
      tier1 = timing.cache_tier1_hits ?? null;
      tier2 = timing.cache_tier2_hits ?? null;
      misses = timing.cache_misses ?? null;
    }
  } catch {
    // Timing not available in output format — use wall clock only.
  }

  return { wallMs, parseParallelMs, tier1, tier2, misses };
}

function median(arr: number[]): number {
  const sorted = [...arr].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 !== 0
    ? sorted[mid]
    : (sorted[mid - 1] + sorted[mid]) / 2;
}

console.log(`Benchmarking pack VFS experiment`);
console.log(`  repo:  ${repoRoot}`);
console.log(`  runs:  ${runs}`);
console.log();

const osResults: RunResult[] = [];
const packResults: RunResult[] = [];

for (let i = 0; i < runs; i++) {
  // OsFs run
  clearCache(repoRoot);
  console.log(`  OsFs run ${i + 1}/${runs}...`);
  osResults.push(runSoll(repoRoot, false));

  // PackVfs run
  clearCache(repoRoot);
  console.log(`  PackVfs run ${i + 1}/${runs}...`);
  packResults.push(runSoll(repoRoot, true));
}

console.log();
console.log("Results (median):");
console.log("─".repeat(60));

const osWall = median(osResults.map((r) => r.wallMs));
const packWall = median(packResults.map((r) => r.wallMs));
const wallDelta = ((packWall - osWall) / osWall) * 100;

console.log(`  Wall clock:     OsFs ${osWall.toFixed(0)}ms  |  PackVfs ${packWall.toFixed(0)}ms  (${wallDelta > 0 ? "+" : ""}${wallDelta.toFixed(1)}%)`);

const osParse = osResults.map((r) => r.parseParallelMs).filter((v): v is number => v !== null);
const packParse = packResults.map((r) => r.parseParallelMs).filter((v): v is number => v !== null);
if (osParse.length > 0 && packParse.length > 0) {
  const osP = median(osParse);
  const packP = median(packParse);
  const parseDelta = ((packP - osP) / osP) * 100;
  console.log(`  parse_parallel: OsFs ${osP.toFixed(0)}ms  |  PackVfs ${packP.toFixed(0)}ms  (${parseDelta > 0 ? "+" : ""}${parseDelta.toFixed(1)}%)`);
}

const lastOs = osResults[osResults.length - 1];
const lastPack = packResults[packResults.length - 1];
if (lastOs.misses !== null) {
  console.log(`  OsFs tiers:     t1=${lastOs.tier1}  t2=${lastOs.tier2}  miss=${lastOs.misses}`);
}
if (lastPack.misses !== null) {
  console.log(`  PackVfs tiers:  t1=${lastPack.tier1}  t2=${lastPack.tier2}  miss=${lastPack.misses}`);
}

console.log();
if (wallDelta < -15) {
  console.log("HYPOTHESIS SUPPORTED: >15% improvement with pack reads.");
} else if (wallDelta > 5) {
  console.log("HYPOTHESIS REJECTED: pack reads are slower than disk reads.");
} else {
  console.log("INCONCLUSIVE: difference is within noise range.");
}
```

- [ ] **Step 2: Run format check**

```bash
bunx oxfmt scripts/bench-pack-vfs.ts
```

- [ ] **Step 3: Commit**

```bash
git add scripts/bench-pack-vfs.ts
git commit -m "feat: add benchmark script for pack VFS experiment"
```

---

### Task 6: Run the experiment and record results

This task is manual — run the benchmark on a real repo and interpret results.

- [ ] **Step 1: Build release binary**

```bash
cargo build --release --bin soll
```

- [ ] **Step 2: Run benchmark on a target repo**

```bash
bun scripts/bench-pack-vfs.ts /path/to/large-repo --runs 5
```

- [ ] **Step 3: Record results**

Add results as a comment in the design spec or create a separate results file. Include:
- Repo name and file count
- Hardware (CPU, disk type)
- Wall clock and parse_parallel_ms medians for both variants
- Cache tier statistics (should show all misses)
- Verdict: hypothesis supported, rejected, or inconclusive
