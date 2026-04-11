# 27 — Discovery: Untracked File Optimization

## Problem

On large repos (personio-web, 93K files), file enumeration in local mode costs ~1 second. The bottleneck is the parallel directory walk needed to find files not in the git index. The git index read itself is fast (~1.5ms from brief-23), but it only knows about tracked files — discovering the full working tree requires walking the filesystem via the `ignore` crate.

The current `DiscoveryMode::Auto` is binary: CI → `GitTracked` (fast), local → `GitAll` (slow). But most local invocations don't need the full walk either.

## Key Insights

1. **Diffing mode doesn't need untracked files.** When a `base_ref` is provided, changes come from `git diff`. Untracked files don't appear in diffs. Unresolved imports to untracked files trigger conservative file-level fallback — the "no false negatives" guarantee is preserved.

2. **The real question is "what files exist?" not "what's tracked vs untracked."** The two-source model (git index + directory walk) is an implementation detail. If a filesystem monitor like Watchman is running, it already maintains the complete file tree in memory. One socket query replaces both the index read (for enumeration) and the walk.

## Design

### Discovery strategy selection

Three-tier automatic selection, no user configuration required:

```
┌─────────────────────────────────┐
│ base_ref provided?              │
│   YES ──► GitTracked (index)    │──► ~1.5ms
│   NO  ──▼                       │
├─────────────────────────────────┤
│ Watchman socket reachable?      │
│   YES ──► WatchmanDiscovery     │──► ~5-10ms (socket IPC)
│   NO  ──▼                       │
├─────────────────────────────────┤
│ Parallel directory walk         │──► ~1s (current behavior)
└─────────────────────────────────┘
```

**Override flag:** `--include-untracked` forces the full file list even when a `base_ref` is present. This is the escape hatch for users who need untracked files in diffing mode.

**CI behavior unchanged:** `Auto` mode still detects CI → `GitTracked`. The new logic only affects the local `GitAll` path.

### Watchman integration

**New crate:** `crates/watchman/` — thin Watchman client over BSER protocol. Depends only on `core`.

**Query:** Single round-trip to get all files in the working tree:

```json
["query", "/path/to/repo", {
  "expression": ["allof",
    ["type", "f"],
    ["not", ["dirname", ".git"]]
  ],
  "fields": ["name"]
}]
```

Minimal filtering in the query (just exclude `.git/`). Existing extension/exclude filters in the discovery layer handle the rest in-memory. This avoids duplicating gitignore logic in the Watchman query and keeps filtering rules in one place.

**Socket discovery (no subprocess):**

1. Parse `.git/config` for `core.fsmonitor` value (direct file read, INI parse).
2. If it references Watchman (heuristic: path contains `watchman`), proceed. If `true` (builtin fsmonitor daemon), skip — not Watchman.
3. Read Watchman socket path from `$WATCHMAN_SOCK` env var, or probe default locations.
4. Attempt socket connect with short timeout (~50ms). If connection fails, fall back silently to the directory walker.

**Protocol:** BSER (Binary SERialization) over Unix domain socket. Documented and stable. The crate implements just enough to send a query and read the response — no full Watchman client.

**Git index still needed for:** Cache validation (OID diffing), stat-based tier-1 cache eligibility, file sizes for the parallel parse phase. The index read stays (~1.5ms), just no longer used for file enumeration when Watchman is available.

**Future extensibility:** `WatchmanDiscovery` implements the existing `SourceDiscovery` trait. A future builtin fsmonitor backend would be another trait implementation — no architecture change needed.

### Changes to existing code

**`crates/discovery/`:**

- `DiscoveryMode` gains no new variants. The Watchman path is an implementation detail inside `discover_all`: try Watchman first, fall back to current git index + parallel walk.
- `discover_tracked` unchanged.

**`DiscoveryOptions`:**

- New field: `include_untracked: bool` (default `false`). When `true`, forces `GitAll` even when a `base_ref` is present. Backing for the `--include-untracked` CLI flag.

**`build_graph_with_mode` in `crates/cli/src/graph_builder.rs`:**

- When `base_ref` is `Some` and `include_untracked` is `false`, force `GitTracked` regardless of the mode argument. This is the "diffing implies tracked-only" rule.

**CLI surface (`crates/cli/`):**

- `--include-untracked` flag on `affected`, `graph`, `inspect` commands. Only meaningful when `--base` is also provided — ignored otherwise.

**No changes to:** parser, resolver, graph engine, store, napi, facts pipeline. Entirely contained in the discovery + CLI layers.

## Performance expectations

| Scenario | Before | After |
|---|---|---|
| `affected --base main` (any repo) | ~1s (walks for untracked) | ~1.5ms (index only) |
| `graph` with Watchman | ~1s (parallel walk) | ~5-10ms (socket query + filter) |
| `graph` without Watchman | ~1s (parallel walk) | ~1s (unchanged) |
| CI | ~1.5ms (already GitTracked) | ~1.5ms (unchanged) |

## Scope boundary

**In scope:**

- Skip untracked walk when `base_ref` is provided
- `--include-untracked` escape hatch flag
- `crates/watchman/` BSER client with socket discovery
- Watchman-based file enumeration in `discover_all`

**Out of scope:**

- Built-in `fsmonitor--daemon` support (future backend)
- File-watching mode / `WatcherDiscovery` (separate feature from tech strategy)
- Watchman configuration or setup — piggyback only on existing installations
- Changes to the pipeline, graph engine, or cache layers
