# Plugin-Scoped Graph Extensions

## Problem

Browser test selection requires two data sources that don't exist in soll's static import graph:

1. **Chunk→source mappings** — produced by bundlers (Vite, webpack) at build time. A chunk like `dist/assets/checkout-a1b2.js` contains sources `src/cart.ts` and `src/checkout.tsx`.
2. **Test→chunk mappings** — discovered by running Playwright tests and observing which chunk URLs the test loaded. Test `e2e/checkout.spec.ts` loaded chunks `checkout-a1b2.js` and `vendor-c3d4.js`.

Together these form a chain: `source → chunk → test`. When a source changes, the affected set should include tests that loaded chunks containing that source.

The current PR (#67) implements this with ad-hoc storage (chunk overlay files, edge store files) and custom merge/query code outside the pipeline. This creates a parallel system that doesn't participate in soll's provision, reducer, or cache mechanisms.

## Design

Extend soll's existing plugin/reducer/provision architecture so that external tools contribute nodes and edges to the graph through the standard pipeline. Plugin-contributed data persists across runs via a plugin store. Provisions gate which plugins are active.

### API Surface (NAPI / TypeScript)

```ts
// Construction — enable provisions at build time
const soll = new Soll({ root, enable: ['bundler', 'browser-test'] });

// Mutation — add plugin-scoped graph data
soll.addNode(chunkPath, { plugin: 'bundler', annotations: { type: 'chunk' } });
soll.addEdge(from, to, { plugin: 'bundler' });

// Query — affected set traverses all enabled plugin data
const affected = soll.getAffectedFiles(changedFiles);

// Persist — commit one plugin's data to disk
soll.commit('bundler');
```

### API Surface (CLI)

```bash
# Enable a plugin provision from the CLI
soll affected --enable bundler

# Equivalent to soll.toml:
# [analysis]
# bundler = true
```

### Provisions

Two new provisions join `KNOWN_PROVISIONS`:

| Provision | Gates | Purpose |
|-----------|-------|---------|
| `bundler` | `BundlerReducer` | Restores chunk nodes + chunk→source edges from the plugin store |
| `browser-test` | `BrowserTestReducer` | Restores test→chunk edges from the plugin store |

Enabled via `soll.toml` (`[analysis] bundler = true`), CLI (`--enable bundler`), or NAPI constructor (`enable: ['bundler']`).

### GraphReducers

Each plugin provision has a corresponding `GraphReducer` that runs during the standard pipeline:

**`BundlerReducer`** — reads `.git/soll/plugins/bundler/data`, deserializes the `PluginSnapshot`, adds chunk `FileNode`s with annotations (e.g. `type: "chunk"`) and chunk→source `FileEdge`s. No-op when the store doesn't exist (first run before any build).

**`BrowserTestReducer`** — reads `.git/soll/plugins/browser-test/data`, deserializes the `PluginSnapshot`, adds test→chunk `FileEdge`s. Validates each edge: if the chunk node exists in the graph (placed by `BundlerReducer`), the edge is valid. If the chunk node is missing (stale data from a previous build), the edge is skipped — the test will be treated as unmapped and selected conservatively.

Pipeline position: both run as `GraphReducer`s after specifier resolution, alongside `JestConfigReducer` / `VitestConfigReducer`.

### Plugin Store

Location: `.git/soll/plugins/<name>/data`

Format: a single postcard-serialized `PluginSnapshot`:

```rust
/// Persisted snapshot of all nodes and edges contributed by a single plugin.
struct PluginSnapshot {
    /// Schema version for forward compatibility.
    schema_version: u32,
    /// Nodes added by this plugin (chunk nodes, URL nodes, etc.).
    nodes: Vec<PluginNode>,
    /// Directed edges added by this plugin (chunk→source, test→chunk).
    edges: Vec<PluginEdge>,
}

/// A plugin-contributed node with its path and annotations.
struct PluginNode {
    /// Git-root-relative path (e.g. `dist/assets/checkout-a1b2.js`).
    path: String,
    /// Raw annotation key-value pairs (postcard-serialized values).
    /// Uses the same format as `Annotation` in soll-core.
    annotations: Vec<(String, Vec<u8>)>,
}

/// A plugin-contributed directed edge.
struct PluginEdge {
    /// Source node path.
    from: String,
    /// Target node path.
    to: String,
}
```

### `commit(pluginName)`

Collects all nodes and edges tagged with `pluginName` from the in-memory tracking, serializes them as a `PluginSnapshot`, writes to `.git/soll/plugins/<pluginName>/data`.

**Semantics**: depends on the plugin's data lifecycle.
- **Bundler** (full replacement): every build produces a complete chunk manifest. `commit('bundler')` writes a fresh snapshot, discarding the previous one.
- **Browser-test** (merge): each test run only covers a subset of tests. `commit('browser-test')` reads the existing snapshot, updates/adds edges for tests that ran in this session, removes edges for tests whose files no longer exist, then writes the merged result. This is equivalent to the current `EdgeStore::compact` behavior.

The `commit` method determines the strategy from the plugin name — `bundler` always replaces, `browser-test` always merges. Future plugins declare their strategy when registering.

### `addNode(path, options)` / `addEdge(from, to, options)`

Extend the existing NAPI graph mutation methods. Both operate on single nodes/edges — batch operations use loops in the caller (e.g. the Vite plugin iterates chunks and calls `addEdge` per source file).

```ts
interface AddNodeOptions {
  /** Plugin that owns this node. Required for commit(). */
  plugin: string;
  /** Typed annotations to set on the node. */
  annotations?: Record<string, unknown>;
}

interface AddEdgeOptions {
  /** Plugin that owns this edge. Required for commit(). */
  plugin: string;
}
```

Internally, the `Soll` NAPI class tracks plugin-scoped mutations in a side table (`HashMap<String, PluginSnapshot>`) that `commit()` serializes. The nodes/edges are also added to the live graph immediately so they participate in queries within the same session.

### `enable` as Constructor Option

```ts
interface GraphOptions {
  root: string;
  include: string[];
  /** Plugin provisions to enable for this graph instance. */
  enable?: string[];
}
```

On the Rust side, `enable` maps to provision flags in `SollConfig` before the pipeline runs. The pipeline's `compose_pipeline` includes the corresponding `GraphReducer`s, which read from the plugin store during `reduce()`.

### Cache Invalidation

Plugin store data is **not** tied to commit manifests. Each plugin manages its own lifecycle:

- **Bundler**: replaced on every build. Content hashes in node annotations let consumers detect staleness.
- **Browser-test**: accumulates across test runs. Stale edges (pointing to chunks that no longer exist) are detected at load time by `BrowserTestReducer` and skipped. `commit` with merge handles cleanup.

The plugin store schema version (`PluginSnapshot::schema_version`) provides forward compatibility — bumping it invalidates all cached plugin data.

### Data Flow

**Vite build:**

```
1. new Soll({ root, enable: ['bundler'] })
2. Pipeline runs → BundlerReducer.reduce() loads previous snapshot (if any)
3. Vite writeBundle hook → soll.addNode(chunkPath, { plugin: 'bundler', ... })
4. Vite writeBundle hook → soll.addEdge(chunkPath, sourcePath, { plugin: 'bundler' })
5. soll.commit('bundler') → writes snapshot to .git/soll/plugins/bundler/data
```

**Playwright test selection:**

```
1. new Soll({ root, enable: ['bundler', 'browser-test'] })
2. Pipeline runs:
   a. BundlerReducer.reduce() → loads chunk nodes + chunk→source edges
   b. BrowserTestReducer.reduce() → loads test→chunk edges
3. soll.getAffectedFiles(changedFiles) → BFS traverses source→chunk→test
4. Test runs, records network URLs → resolves URLs to chunk paths
5. soll.addEdge(testFile, chunkPath, { plugin: 'browser-test' })
6. soll.commit('browser-test') → merges into existing snapshot, writes
```

**CLI:**

```
soll affected --enable bundler
→ sets bundler provision
→ pipeline includes BundlerReducer
→ chunk nodes appear in affected output
```

### What This Replaces

| Current (PR #67) | New |
|---|---|
| `crates/store/src/chunk_overlay.rs` (read/write) | Plugin store `.git/soll/plugins/bundler/data` |
| `crates/store/src/test_chunk_edges.rs` (EdgeStore) | Plugin store `.git/soll/plugins/browser-test/data` |
| `crates/graph/src/chunk_merge.rs` | `BundlerReducer` GraphReducer |
| `--include-chunks` CLI flag | `--enable bundler` CLI flag |
| `mergeChunkOverlay()` NAPI method | Constructor `enable: ['bundler']` |
| `loadOverlay()` / `loadEdges()` / `appendEdge()` | `addNode()` / `addEdge()` / `commit()` |
| `writeChunkOverlay()` standalone function | `addNode()` + `addEdge()` + `commit()` |

### Test→Chunk Storage Model

Each test→chunk entry persists:
- `from`: test file path (stable across builds)
- `to`: chunk file path (changes when content hash in filename changes)

Chunk content hashes are stored as annotations on chunk nodes (by the bundler plugin). The `BrowserTestReducer` validates edges at load time: if the target chunk node doesn't exist in the graph (bundler hasn't committed yet, or chunk was removed), the edge is skipped. This causes the test to be treated as unmapped and run conservatively.

For accumulated edge data, `commit('browser-test')` performs a read-modify-write:
1. Read existing snapshot
2. Update edges for tests that ran in this session
3. Remove edges for tests whose files no longer exist
4. Write merged snapshot

### Non-Goals

- **URL storage**: raw URLs are ephemeral. They're resolved to chunk paths at recording time and discarded.
- **Source-file fallback in edge data**: the chunk→source mapping lives in the bundler plugin's data, not duplicated in each test→chunk edge.
- **Chunk content hash in edges**: chunk content hashes are annotations on chunk nodes, not duplicated in edges. Staleness is detected by node absence, not hash comparison.

### Open Questions

None — all design decisions resolved during brainstorming.
