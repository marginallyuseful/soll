# Feature Brief 17 — Source Discovery: Automatic File & Change Detection

## Problem

Today, every consumer of FileScope must assemble its own file list before calling the graph pipeline. The NAPI binding requires an explicit `files: Vec<String>`, the CLI takes `--changed` paths, and integration tests implement ad-hoc `collect_ts_files` walkers. This creates three problems:

1. **Friction.** Users must wire up file-discovery glue before they get any value. A zero-config promise rings hollow when the first thing you do is write a glob walk.
2. **Duplication.** Every adapter, test harness, and CI script re-implements the same "find source files" logic with slightly different exclusion rules and extension lists.
3. **Correctness risk.** Ad-hoc walkers silently diverge from what git knows about. Untracked files leak into CI graphs; `.gitignore`d build artifacts appear in local runs; dirty files are missed.

The right default is: FileScope discovers its own inputs. Users who need control can override, but the common case should be plug-and-play.

---

## Desired Outcome

- **CI case (clean checkout):** FileScope discovers ALL files known to git (`git ls-files`). No user-supplied file list required.
> CI case for changed files - on non-default branches it is changes relative to merge-base, on default branch changes since last build; default to HEAD^1 for now

- **Local case (developer workstation):** FileScope discovers all tracked files PLUS dirty (modified/staged) and untracked files. This ensures local graph builds reflect reality, including files not yet committed.
- **Changed-file detection:** FileScope computes the set of changed files itself (via `git diff` / `git status`) rather than requiring the caller to pass `--changed`. The default base ref is configurable (e.g., `main`, `HEAD~1`, merge-base).
- **Speed:** Source discovery must be a sub-second operation even for large monorepos (50k+ files). It is a precondition for all downstream analysis and must never be the bottleneck.
- **Override / opt-out:** Users can still pass explicit file lists or changed-file lists. When provided, these override the automatic discovery. This is the escape hatch, not the default.
- **Future-ready:** The design must accommodate a file-watching backend (e.g., Watchman, `inotify`, `FSEvents`) without restructuring. The watcher would be an alternative `SourceDiscovery` implementation that keeps the file set incrementally up to date, but implementing it is out of scope for now.

---

## Architecture

### New component: `SourceDiscovery` (trait + implementations)

Source discovery is a **distinct component** from fact collection. Facts answer "what does this file contain?". Discovery answers "which files exist right now?". Keeping them separate means:

- Discovery can be swapped (git-based, watcher-based, explicit list) without touching the parsing pipeline.
- Discovery results can be cached/reused across multiple pipeline runs.
- The discovery component can be tested in isolation.

```
┌──────────────────────┐
│  SourceDiscovery     │  ← new component
│  (trait)             │
├──────────────────────┤
│  GitSourceDiscovery  │  ← git ls-files + status
│  ExplicitSources     │  ← user-provided file list (override)
│  (WatcherDiscovery)  │  ← future: Watchman/inotify/FSEvents
└──────────┬───────────┘
           │ SourceSnapshot { all_files, changed_files }
           ▼
┌──────────────────────┐
│  FactsPipelineBuilder│  ← existing, unchanged
│  (fact collection)   │
└──────────────────────┘
```

### `SourceDiscovery` trait

```rust
/// Discovers the set of source files and optionally the set of changed files.
pub trait SourceDiscovery {
    /// Discover all source files in the project.
    ///
    /// Returns a snapshot of the file universe and, when determinable,
    /// the subset of files that have changed relative to a base.
    fn discover(&self, root: &Path, options: &DiscoveryOptions) -> Result<SourceSnapshot, DiscoveryError>;
}
```

### `SourceSnapshot`

```rust
/// The result of source discovery: which files exist and which changed.
pub struct SourceSnapshot {
    /// All source files in the project (absolute paths).
    pub all_files: Vec<PathBuf>,
    /// Files that changed relative to a base ref, if determinable.
    /// `None` means "change detection was not requested or not available".
    pub changed_files: Option<Vec<PathBuf>>,
}
```

### `DiscoveryOptions`

```rust
pub struct DiscoveryOptions {
    /// How to discover files. Defaults to `DiscoveryMode::Auto`.
    pub mode: DiscoveryMode,
    /// Base ref for change detection (e.g., "main", "HEAD~1").
    /// When `None`, changed_files in the snapshot will be `None`.
    pub base_ref: Option<String>,
    /// File extensions to include. `None` means use language-specific defaults.
    pub extensions: Option<Vec<String>>,
    /// Additional paths/globs to exclude beyond .gitignore.
    pub exclude: Vec<String>,
}

pub enum DiscoveryMode {
    /// Auto-detect: CI (clean checkout) uses git-only; local uses git + dirty + untracked.
    Auto,
    /// Only files known to git (git ls-files).
    GitTracked,
    /// Git tracked + modified + untracked (local development).
    GitAll,
    /// User-provided explicit file list (opt-out from discovery).
    Explicit(Vec<PathBuf>),
}
```

### `GitSourceDiscovery` implementation


> discuss which option is preferrable for performance / ergonomics
The git-based implementation shells out to git (or uses `gix`/`gitoxide` for in-process access) to collect files:

1. **All tracked files:** `git ls-files` — returns every file known to the index.
2. **Modified files (staged + unstaged):** `git diff --name-only HEAD` + `git diff --name-only --cached`.
3. **Untracked files:** `git ls-files --others --exclude-standard`.
4. **Changed files (vs base):** `git diff --name-only <base>...HEAD` for the merge-base diff.

All paths are converted to absolute using the repository root, then filtered by extension and exclusion rules.

**CI detection heuristic:** When `DiscoveryMode::Auto`, the implementation checks for common CI environment variables (`CI`, `GITHUB_ACTIONS`, `GITLAB_CI`, `JENKINS_URL`, etc.). In CI, it uses `GitTracked` (clean checkout assumption). Locally, it uses `GitAll`.

### Integration points

#### NAPI binding

The `BuildGraphInput` gains an optional discovery mode. When `files` is empty/absent, discovery runs automatically:

```typescript
// Before (explicit file list required):
buildGraph({ root: '/repo', include: ['src/a.ts', 'src/b.ts'] })

// After (plug-and-play default):
buildGraph({ root: '/repo' })

// Override when needed:
buildGraph({ root: '/repo', include: ['src/a.ts', 'src/b.ts'] })
```

#### CLI

The CLI gains automatic discovery as the default. Explicit `--files` overrides it:

```bash
# Zero-config: discovers files automatically
filescope affected --base main

# Override: explicit file list
filescope affected --base main --files src/a.ts src/b.ts

# Override: explicit changed files (skips git diff)
filescope affected --changed src/a.ts src/b.ts
```

#### `FactsPipelineBuilder`

The pipeline builder itself does NOT change. It still takes `&[PathBuf]`. Discovery happens upstream and feeds into it. This keeps the pipeline pure and testable.

### Crate placement

> show the internal api for this, how would this integrate with the filefacts and reducer pipeline? i'm thinking we have a distinct file discovery phase (and possibly means to trigger reaction to file changes in a later watch mode?)

This component belongs in a new `crates/discovery/` crate:

- Depends on: `core` (for types, VFS trait, diagnostics).
- Depended on by: `cli`, `napi`.
- Does NOT depend on: `parser`, `resolver`, `graph`, `facts` (discovery is upstream of all analysis).

```
crates/
  discovery/    # NEW — file discovery and change detection
  core/         # shared types
  parser/       # tree-sitter parsing
  ...
```

---

## File Manifest

| File | Action | Description |
|------|--------|-------------|
| `crates/discovery/Cargo.toml` | create | New crate for source discovery. |
| `crates/discovery/src/lib.rs` | create | Trait definition, types, re-exports. |
| `crates/discovery/src/types.rs` | create | `SourceSnapshot`, `DiscoveryOptions`, `DiscoveryMode`, `DiscoveryError`. |
| `crates/discovery/src/git.rs` | create | `GitSourceDiscovery` implementation. |
| `crates/discovery/src/explicit.rs` | create | `ExplicitSources` pass-through for override case. |
| `crates/discovery/README.md` | create | Crate documentation. |
| `crates/napi/src/graph_api.rs` | update | Make `files` optional; run discovery when absent. |
| `crates/cli/src/main.rs` | update | Wire discovery as default; `--files` override. |
| `docs/concept.md` | update | Document plug-and-play discovery philosophy. |
| `docs/tech-strategy.md` | update | Add discovery component to architecture. |

---

## Task Breakdown

### DISC-001 — Core types and trait

- Define `SourceDiscovery` trait, `SourceSnapshot`, `DiscoveryOptions`, `DiscoveryMode`, `DiscoveryError` in `crates/discovery/src/types.rs`.
- Export from `lib.rs`.
- Unit tests for type construction and defaults.

### DISC-002 — `ExplicitSources` implementation

- Implement `SourceDiscovery` for the explicit/override case (pass-through).
- Validates that all provided paths exist (optional diagnostic for missing files).
- Unit tests with `MemoryFs` or path-only assertions.

### DISC-003 — `GitSourceDiscovery` — tracked files

- Implement `git ls-files` based discovery for `GitTracked` mode.
- Extension filtering and exclusion rules.
- Integration test against the file-scopr repo itself.

### DISC-004 — `GitSourceDiscovery` — dirty & untracked files

- Extend `GitSourceDiscovery` for `GitAll` mode: add modified, staged, and untracked files.
- Deduplication with tracked files.
- CI auto-detection heuristic for `Auto` mode.

### DISC-005 — `GitSourceDiscovery` — changed file detection

- Implement `git diff --name-only <base>...HEAD` for change detection.
- Handle missing base ref gracefully (diagnostic, not crash).
- Unit/integration tests for merge-base diff.

### DISC-006 — NAPI integration

- Make `files`/`include` optional in `JsGraphOptions`.
- When absent, run `GitSourceDiscovery` before calling `FactsPipelineBuilder`.
- Backward compatible: explicit file list still works as before.

### DISC-007 — CLI integration

- Wire `GitSourceDiscovery` as default for `filescope affected`.
- Add `--files` flag for explicit override.
- Keep `--changed` for explicit changed-file override.

---

## Verification

```bash
# Unit tests for discovery types and implementations
cargo xtask verify --filter discovery

# Integration: discovery against real git repo
cargo test -p filescope-discovery -- --ignored

# Full pipeline: ensure NAPI and CLI still pass
cargo xtask verify
```

---

## Future: File Watching

The `SourceDiscovery` trait is designed to accommodate a `WatcherDiscovery` implementation that:

- Subscribes to filesystem events (Watchman, `inotify`, `FSEvents`, `ReadDirectoryChangesW`).
- Maintains an incrementally-updated `SourceSnapshot`.
- Exposes a `subscribe()` method for push-based notifications.

This is explicitly **out of scope** for the initial implementation but the trait boundary is drawn so that adding it requires no changes to the pipeline or consumers — only a new `SourceDiscovery` implementation.
