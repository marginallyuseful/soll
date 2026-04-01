# Plan: Source Discovery (Brief 17)

## Context

Every FileScope consumer (NAPI, CLI, integration tests) must assemble its own file list before calling the graph pipeline. This creates friction (users write glob walkers), duplication (every adapter re-implements discovery), and correctness risk (ad-hoc walkers diverge from git). We're adding a `crates/discovery/` crate that discovers files via git automatically — plug-and-play by default, with explicit overrides as an escape hatch.

**Brief:** `docs/briefs/17-source-discovery.md`

## Key Design Decisions

1. **`DiscoveryMode` has no `Explicit` variant.** `ExplicitSources` is a separate `SourceDiscovery` impl. This avoids `GitSourceDiscovery` receiving a mode unrelated to git.
2. **Use `gix` (gitoxide) instead of shelling out to `git`.** In-process git operations via `gix` are faster (no process spawn), more portable (no `git` binary dependency), and directly testable against temp repos created with `gix` APIs. No `GitCli` trait indirection needed.
3. **Discovery does NOT depend on `FileCategory`.** Takes raw extension lists (`Option<Vec<String>>`). Keeps dependency on `core` minimal.
4. **`is_ci()` is a standalone public function.** Callers (CLI, NAPI) can use it independently.
5. **Paths in `SourceSnapshot` are absolute.** The downstream pipeline (`FactsPipelineBuilder`) already receives absolute paths and relativizes them internally.
6. **Testability via real temp repos.** Since `gix` is in-process, tests create real git repos in `tempdir` using `gix::init()` / `gix::init::bare()` and populate them. No mock traits needed.

## gix API Mapping

| Operation | git CLI equivalent | gix API |
|-----------|-------------------|---------|
| All tracked files | `git ls-files` | `repo.index()` → iterate entries |
| Untracked files | `git ls-files --others --exclude-standard` | `repo.status()` with `UntrackedFiles::Files` → filter `DirectoryContents` |
| Modified/staged | `git diff --name-only HEAD` | `repo.status().index_worktree_status()` → filter `Modification` items |
| Changed vs base | `git diff --name-only base...HEAD` | `repo.diff_tree_to_tree(base_tree, head_tree)` |
| Merge base | `git merge-base A B` | `repo.merge_bases()` or revision walking |

**Dependency:** `gix = { version = "0.72", default-features = false, features = ["blocking-io", "status", "index", "revision"] }`

## Dependency Graph

```
DISC-001 (types + error + crate scaffold)
  └─> DISC-002 (SourceDiscovery trait + ExplicitSources + is_ci + filters)
        └─> DISC-003 (GitSourceDiscovery — GitTracked via gix index)
              ├─> DISC-004 (GitAll + Auto via gix status)
              └─> DISC-005 (changed file detection via gix diff_tree_to_tree)
                    └─> DISC-006 (NAPI integration)
                          └─> DISC-007 (CLI integration)
```

## Tasks

### DISC-001 — Create discovery crate with types and error

Create `crates/discovery/` crate with foundational types.

**Types:**
```rust
// types.rs
#[derive(Debug, Clone)]
pub struct SourceSnapshot {
    /// All source files in the project (absolute paths).
    pub all_files: Vec<PathBuf>,
    /// Files that changed relative to a base ref, if determinable.
    pub changed_files: Option<Vec<PathBuf>>,
}

#[derive(Debug, Clone, Default)]
pub enum DiscoveryMode {
    /// Auto-detect: CI uses GitTracked; local uses GitAll.
    #[default]
    Auto,
    /// Only files known to git (index entries).
    GitTracked,
    /// Git tracked + modified + untracked (local development).
    GitAll,
}

#[derive(Debug, Clone, Default)]
pub struct DiscoveryOptions {
    /// How to discover files. Defaults to Auto.
    pub mode: DiscoveryMode,
    /// Base ref for change detection (e.g., "main", "HEAD~1").
    pub base_ref: Option<String>,
    /// File extensions to include (without dot). None = no filtering.
    pub extensions: Option<Vec<String>>,
    /// Path prefixes to exclude (relative to root).
    pub exclude: Vec<String>,
}

// error.rs
#[derive(Debug, thiserror::Error)]
pub enum DiscoveryError {
    /// A gix operation failed.
    #[error("git error: {0}")]
    Git(#[from] Box<dyn std::error::Error + Send + Sync>),
    /// An I/O error encountered during discovery.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// The specified base ref could not be resolved.
    #[error("invalid base ref '{ref_name}': {reason}")]
    InvalidBaseRef { ref_name: String, reason: String },
}
```

**Deliverables:** `crates/discovery/Cargo.toml`, `src/lib.rs`, `src/types.rs`, `src/error.rs`, `tests/types_tests.rs`, `README.md`
**Test filter:** `test(types_tests::)`
**Verify:** `cargo xtask verify --filter types_tests`
**Depends on:** nothing

**Reference files:**
- `crates/facts/Cargo.toml` — Cargo.toml template (`edition.workspace`, `license.workspace`, `[lints] workspace`)
- `crates/lockfile/src/error.rs` — thiserror pattern
- `crates/facts/README.md` — README template

---

### DISC-002 — SourceDiscovery trait, ExplicitSources, is_ci, filter helpers

Define the public trait, the explicit override impl, CI detection, and shared filtering helpers.

**Signatures:**
```rust
// traits.rs
pub trait SourceDiscovery {
    /// Discover source files and optionally changed files.
    fn discover(&self, root: &Path, options: &DiscoveryOptions) -> Result<SourceSnapshot, DiscoveryError>;
}

// explicit.rs
pub struct ExplicitSources {
    files: Vec<PathBuf>,
    changed: Option<Vec<PathBuf>>,
}
impl ExplicitSources {
    pub fn new(files: Vec<PathBuf>) -> Self;
    pub fn with_changed(self, changed: Vec<PathBuf>) -> Self;
}
impl SourceDiscovery for ExplicitSources { /* pass-through with filtering */ }

// ci.rs
/// Returns true when running in a known CI environment.
/// Checks: CI, GITHUB_ACTIONS, GITLAB_CI, JENKINS_URL, CIRCLECI, TRAVIS, BUILDKITE, CODEBUILD_BUILD_ID, TF_BUILD.
pub fn is_ci() -> bool;

// filter.rs (internal)
pub(crate) fn filter_by_extensions(files: Vec<PathBuf>, extensions: &[String]) -> Vec<PathBuf>;
pub(crate) fn filter_by_excludes(files: Vec<PathBuf>, root: &Path, excludes: &[String]) -> Vec<PathBuf>;
pub(crate) fn apply_filters(files: Vec<PathBuf>, root: &Path, options: &DiscoveryOptions) -> Vec<PathBuf>;
```

**Deliverables:** `src/traits.rs`, `src/explicit.rs`, `src/ci.rs`, `src/filter.rs`, `tests/explicit_tests.rs`, `tests/ci_tests.rs`, `tests/filter_tests.rs`
**Test filter:** `test(explicit_tests::) | test(ci_tests::) | test(filter_tests::)`
**Verify:** `cargo xtask verify --filter "explicit_tests|ci_tests|filter_tests"`
**Depends on:** DISC-001

**Tests:**
- `explicit_tests`: returns all files, filters by extension, filters by exclude, changed_files None by default, with_changed populates it
- `ci_tests`: `is_ci_returns_false_without_env_vars`
- `filter_tests`: extension filter keeps `.ts`/`.tsx` drops `.rs`, exclude filter drops `vendor/` prefix, no-op when extensions is None, no-op when exclude is empty

---

### DISC-003 — GitSourceDiscovery (GitTracked mode via gix index)

Implement `SourceDiscovery` for `GitSourceDiscovery` handling `GitTracked` mode by reading the git index via `gix`.

```rust
// git.rs
pub struct GitSourceDiscovery;

impl GitSourceDiscovery {
    pub fn new() -> Self;
}

impl SourceDiscovery for GitSourceDiscovery {
    fn discover(&self, root: &Path, options: &DiscoveryOptions) -> Result<SourceSnapshot, DiscoveryError> {
        // 1. gix::open(root) or gix::discover(root)
        // 2. repo.index() → iterate entries → collect paths
        // 3. Convert to absolute: root.join(entry_path)
        // 4. apply_filters(files, root, options)
        // 5. Return SourceSnapshot { all_files, changed_files: None }
    }
}
```

**Deliverables:** `src/git.rs`, `tests/git_tracked_tests.rs`
**Test filter:** `test(git_tracked_tests::)`
**Verify:** `cargo xtask verify --filter git_tracked_tests`
**Depends on:** DISC-002

**Tests (real temp git repos via `tempfile` + `gix::init`):**
- `git_tracked_returns_index_entries` — init repo, add files, commit, discover → all files present
- `git_tracked_paths_are_absolute` — all paths start with root
- `git_tracked_filters_by_extension` — with `extensions: Some(vec!["ts"])`, `.rs` files excluded
- `git_tracked_filters_by_exclude` — with `exclude: ["vendor/"]`, vendor paths excluded
- `git_tracked_empty_repo` — empty index → empty snapshot
- `git_tracked_changed_files_none` — changed_files is None when no base_ref

---

### DISC-004 — Extend GitSourceDiscovery (GitAll + Auto via gix status)

Extend `discover()` for `GitAll` mode using `gix` status API to include modified and untracked files, and `Auto` mode using `is_ci()`.

- **GitAll:** `repo.index()` entries + `repo.status()` with `UntrackedFiles::Files` for untracked + modified files, deduplicated
- **Auto:** `is_ci()` → `GitTracked`, else → `GitAll`

**Deliverables:** `src/git.rs` (extended), `tests/git_all_tests.rs`
**Test filter:** `test(git_all_tests::)`
**Verify:** `cargo xtask verify --filter git_all_tests`
**Depends on:** DISC-003

**Tests (real temp git repos):**
- `git_all_includes_untracked_files` — add untracked file to worktree, discover → appears in all_files
- `git_all_includes_modified_files` — modify tracked file, discover → appears in all_files
- `git_all_deduplicates` — modified tracked file appears only once
- `git_all_filters_applied` — extension filter applies to merged set
- `auto_delegates_to_tracked_in_ci` — with `CI=true` env var, untracked files NOT included
- `auto_delegates_to_all_locally` — without CI env, untracked files included

---

### DISC-005 — Add changed-file detection via gix tree diff

When `options.base_ref` is `Some(ref)`: resolve the ref, compute merge-base, diff trees, populate `changed_files`.

```rust
// In GitSourceDiscovery::discover:
// 1. repo.rev_parse_single(base_ref) → base commit
// 2. repo.merge_bases(base_id, head_id) → merge base
// 3. repo.diff_tree_to_tree(merge_base_tree, head_tree) → changed paths
// 4. Convert to absolute, apply_filters
// 5. Set snapshot.changed_files = Some(filtered)
```

Invalid ref → `DiscoveryError::InvalidBaseRef`.

**Deliverables:** `src/git.rs` (extended), `tests/changed_tests.rs`
**Test filter:** `test(changed_tests::)`
**Verify:** `cargo xtask verify --filter changed_tests`
**Depends on:** DISC-003

**Tests (real temp git repos):**
- `changed_files_populated_with_base_ref` — create branch, add file, commit, discover with base → changed_files contains new file
- `changed_files_none_without_base_ref` — no base_ref → changed_files is None
- `changed_files_are_absolute` — all paths start with root
- `changed_files_filtered` — extension/exclude filters apply to changed set
- `invalid_base_ref_returns_error` — non-existent ref → `DiscoveryError::InvalidBaseRef`

---

### DISC-006 — NAPI integration

Make `include` optional in `JsGraphOptions`. When empty, run `GitSourceDiscovery::new().discover()`. Add `base_ref` option.

**Key changes to `crates/napi/src/graph_api.rs`:**
- `BuildGraphInput.files` empty → run discovery
- Add `base_ref: Option<String>` to `BuildGraphInput`
- Store `changed_files` from snapshot for `get_affected_files_inner`

**Deliverables:** `crates/napi/src/graph_api.rs`, `crates/napi/Cargo.toml`
**Test filter:** `test(discovery_integration)`
**Verify:** `cargo xtask verify --filter discovery_integration`
**Depends on:** DISC-004, DISC-005

**Reference files:**
- `crates/napi/src/graph_api.rs` — current `BuildGraphInput`, `build_graph_inner`
- `crates/napi/src/conversions.rs` — `JsGraphOptions` struct

---

### DISC-007 — CLI integration

Wire discovery as default for `filescope affected`. Add `--files` and `--base` flags.

**Key changes to `crates/cli/src/main.rs`:**
- Add `--files Vec<PathBuf>` (explicit source override) and `--base Option<String>` (base ref)
- When `--files` empty: `GitSourceDiscovery::new().discover()`
- When `--files` provided: `ExplicitSources::new(files)`
- When `--changed` provided: override `snapshot.changed_files`

**Deliverables:** `crates/cli/src/main.rs`, `crates/cli/Cargo.toml`
**Test filter:** `test(discovery_cli)`
**Verify:** `cargo xtask verify --filter discovery_cli`
**Depends on:** DISC-006

**Reference files:**
- `crates/cli/src/main.rs` — current `AffectedArgs`, `run_affected`

## Phases

| Phase | Tasks | Description |
|-------|-------|-------------|
| 1 | DISC-001 | Foundation types + crate scaffold |
| 2 | DISC-002 | Trait, ExplicitSources, is_ci, filter helpers |
| 3 | DISC-003 | Git tracked files via gix index |
| 4 | DISC-004, DISC-005 | GitAll/Auto + changed detection (parallel) |
| 5 | DISC-006, DISC-007 | NAPI + CLI integration (sequential) |

## Verification

```bash
# Per-task: cargo xtask verify --filter <test_filter>
# Full pipeline after all tasks:
cargo xtask verify
# Post-plan (if plan auto-archives):
cargo xtask verify --post-plan
```
