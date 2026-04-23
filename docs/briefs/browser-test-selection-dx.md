# Brief: Browser Test Selection DX

Revision of the Playwright test selection DX from [`playwright-test-selection.md`](./playwright-test-selection.md). This brief supersedes the DX surface and integration architecture of the original brief. The core analysis (sourcemap theory, network recording primitives, route plugins, spike findings) remains valid — this brief changes **how** the system is presented to users, not **what** it computes.

## Problem

The original brief requires three integration points for Playwright test selection:

1. **Reporter + globalSetup** in `playwright.config.ts`
2. **Per-file import swap** (`@playwright/test` → `@soll/playwright`) in every test file

This is too much ceremony. Jest needs one config line. Bun needs one config line. Playwright should not need three touchpoints plus build orchestration.

Additional DX problems:
- The per-file import swap conflicts with existing fixture chains (most real projects already have custom `test` fixtures)
- The mental model leaks Playwright internals (globalSetup/fixture/reporter cooperation)
- The sourcemap manifest step burdens integrators with build orchestration

## Design Principles

1. **Fixture mixin, not import swap.** Users compose `sollFixtures` into their existing fixture chain. No per-file changes.
2. **No reporter, no globalSetup.** The fixture handles selection, recording, and persistence entirely.
3. **Bundler plugins eliminate build orchestration.** Chunk-to-source mappings are produced as a side effect of the build the user is already running.
4. **Chunks are graph nodes.** Build output chunks are annotated nodes in soll's import graph, with edges to source files. Test-to-chunk relationships are annotated edges, cache-keyed by both test and chunk content hashes. Selection is `soll affected` — no separate algorithm, no separate store.
5. **NAPI stays tool-agnostic.** The native layer exposes graph primitives, not Playwright-specific methods.
6. **Everything in the graph.** No separate mapping store. Chunk nodes, test-to-chunk edges, and their annotations all live in soll's graph and cache.

## Target DX

Two one-liners. That's it.

```typescript
// 1. Build config — add bundler plugin (one line)
import soll from "@soll/vite";
export default defineConfig({ plugins: [soll()] });

// 2. Test fixtures — compose soll into fixture chain (one line)
import { sollFixtures } from "@soll/playwright";
export const test = base.extend(sollFixtures);
```

No reporter config. No globalSetup. No build orchestration step. No per-file import changes.

For users with no custom fixtures at all, a pre-composed convenience:

```typescript
import { test, expect } from "@soll/playwright";
```

## Architecture

```
BUILD TIME                          TEST TIME
──────────                          ─────────

Bundler plugin                      Playwright fixture (sollFixtures)
  │                                   │
  ├─ hooks into module graph          ├─ NAPI: check test→chunk edge validity
  │  (not sourcemaps)                 │  (keyed by test hash + chunk content hash)
  │                                   │
  ├─ NAPI: replace chunk nodes        ├─ valid edges: soll affected traversal
  │  + chunk→source edges             │  stale edges: use annotation sourceFiles
  │  (full replacement per build)     │
  │                                   ├─ skip unaffected (testInfo.skip)
  └─ works in build + dev mode        ├─ record URLs (page.on('response'))
                                      └─ NAPI: write test→chunk edges
                                           with sourceFiles annotation
```

### Key insight: everything in the graph

**Chunks as graph nodes.** Build output chunks are annotated nodes (`kind: chunk`) with edges to the source files compiled into them. The bundler plugin does full replacement of all chunk nodes on every build — there is no reliable way to hash a build, so the plugin clears all chunk nodes and writes the new set.

**Test-to-chunk as annotated edges.** When a test runs, the fixture records which chunks it loaded and writes edges from the test file node to chunk nodes. These edges are cache-keyed by `hash(test_content) + hash(chunk_content)`.

**Cache invalidation is structural:**
- **Chunk content unchanged** (same content hash after rebuild): test→chunk edge is valid. Most chunks survive a rebuild — only chunks containing changed source files get new content hashes.
- **Chunk content changed** (different content hash): edge is stale. The annotation's `sourceFiles` list is used for conservative selection. Test re-runs, which refreshes the edge.
- **Test file changed**: test content hash changes, all its edges are stale, test re-runs.
- **New test** (no edges): always runs, records edges on first run.

**No separate mapping store.** The graph and its cache are the only persistence layer.

## Component 1: Chunk Nodes in the Import Graph

Build output chunks are annotated nodes in soll's import graph with `kind: chunk`. Each chunk node has edges to the source files compiled into it.

### Node model

| Field | Description |
|-------|-------------|
| Path | Git-root-relative chunk path (e.g., `dist/assets/checkout-a1b2.js`) |
| Kind | `chunk` — distinguishes from source file nodes |
| Content hash | Hash of the chunk file content (used for edge cache keys) |
| Edges | Directed edges to each source file in the chunk |

### Graph behavior

- **`soll affected --changed src/cart.ts`** walks reverse edges through chunk nodes to find affected tests. Chunk nodes are intermediate — they participate in traversal but are not themselves "affected" in the user-facing sense.
- **`soll inspect dist/assets/checkout-a1b2.js`** shows the source files in the chunk.
- **Default CLI output excludes chunk nodes.** They are build artifacts, not source files. An opt-in flag (e.g., `--include-chunks`) reveals them for debugging.

### Full replacement on rebuild

The bundler plugin replaces all chunk nodes on every build:
1. Clear all nodes with `kind: chunk`
2. Add new chunk nodes with edges to source files
3. Each chunk node records its content hash

No incremental diffing. No staleness detection. The plugin always writes the complete current state.

### NAPI surface

```typescript
clearAnnotatedNodes(root: string, kind: string): void
addAnnotatedNode(root: string, path: string, kind: string, contentHash: string, edges: string[]): void
```

### Producers

| Producer | Data source | When |
|----------|-------------|------|
| Bundler plugins (`@soll/vite`, etc.) | Module graph API | Build completion / HMR rebuild |

The bundler plugin path uses the module graph, which is:
- Always available (no "enable sourcemaps" config requirement)
- More direct than sourcemaps (chunk → modules, not chunk → sourcemap → sources[])
- Available in both build and dev server mode

## Component 2: Test-to-Chunk Edges

When a test runs, the fixture records which chunks it loaded by writing annotated edges from the test file node to chunk nodes.

### Edge model

| Field | Description |
|-------|-------------|
| Source | Test file node (e.g., `e2e/checkout.spec.ts`) |
| Target | Chunk node (e.g., `dist/assets/checkout-a1b2.js`) |
| Cache key | `hash(test_file_content) + hash(chunk_file_content)` |
| Annotation | `{ sourceFiles: ["src/cart.ts", ..."], recordedUrls: ["/assets/checkout-a1b2.js", ...] }` |

### Cache key semantics

The edge is valid when **both** hashes match their current values:

| Test file | Chunk content | Edge state | Selection behavior |
|-----------|--------------|------------|-------------------|
| Unchanged | Unchanged | **Valid** | Traverse chunk → source files (authoritative) |
| Changed | Any | **Stale** | Test re-runs (test behavior may have changed) |
| Unchanged | Changed | **Stale** | Use annotation `sourceFiles` for conservative selection. Test re-runs to refresh. |
| — | — | **Missing** | New test or first run. Always runs. |

### Why chunk content hash works

When you change `src/cart.ts` and rebuild:
- The chunk **containing** `cart.ts` gets a new content hash → edge to that chunk is stale → test selected
- All **other** chunks have the same content hash → edges are still valid → tests that only loaded unchanged chunks are skipped

Most rebuilds only change a few chunks. The majority of test→chunk edges remain valid. This is the correct selection behavior — only tests affected by actually-changed chunks re-run.

### Stale edge fallback

When an edge is stale (chunk content hash changed), the edge annotation's `sourceFiles` provides a conservative fallback:
- If any file in the annotation's `sourceFiles` is in the changed set → test is selected
- This covers the case where the chunk was rebuilt but the test might still depend on changed source files
- The test re-runs, which writes fresh edges with current hashes

### Ephemeral edges (not persisted to graph cache)

Test→chunk edges are **ephemeral** — computed at recording time and cached via the edge cache key mechanism, but not persisted as permanent graph structure. They exist in the cache layer, not the graph layer. The graph's source-of-truth edges are: source→source (import graph) and chunk→source (bundler plugin).

### NAPI surface

```typescript
writeTestChunkEdge(root: string, testPath: string, chunkPath: string, annotation: {
  sourceFiles: string[];
  recordedUrls: string[];
}): void

getTestChunkEdges(root: string, testPath: string): Array<{
  chunkPath: string;
  valid: boolean;  // both hashes match current state
  annotation: { sourceFiles: string[]; recordedUrls: string[] };
}>
```

## Component 3: Bundler Plugins

Four packages. Each hooks into its bundler's lifecycle to extract the chunk → source file mapping from the module graph and adds chunk nodes + edges to soll's graph via NAPI.

### `@soll/vite`

```typescript
import soll from "@soll/vite";
export default defineConfig({ plugins: [soll()] });
```

| Hook | Mode | What it does |
|------|------|-------------|
| `generateBundle` | Build | Iterate `OutputChunk.modules` → chunk path + source files |
| `writeBundle` | Build | NAPI: clear chunk nodes, add new chunk nodes + edges |
| `configureServer` + `handleHotUpdate` | Dev | Rebuild chunk nodes from `server.moduleGraph` on each HMR update |

### `@soll/webpack`

```typescript
const { SollPlugin } = require("@soll/webpack");
module.exports = { plugins: [new SollPlugin()] };
```

| Hook | What it does |
|------|-------------|
| `compilation.hooks.afterOptimizeChunkModules` | Read `chunkGraph.getChunkModules(chunk)` → source files |
| `compiler.hooks.afterEmit` | NAPI: clear chunk nodes, add new chunk nodes + edges |

### `@soll/next`

```typescript
import { withSoll } from "@soll/next";
export default withSoll({ /* next config */ });
```

Wraps `next.config.ts` to inject the webpack plugin. Knows about `.next/` output conventions.

### `@soll/esbuild`

```typescript
import { soll } from "@soll/esbuild";
await esbuild.build({ plugins: [soll()], metafile: true });
```

Uses esbuild's `metafile.outputs[chunk].inputs` — already a chunk → source mapping. Plugin reformats and calls NAPI to add chunk nodes.

### Shared configuration

All plugins accept an optional config:

```typescript
soll({
  /** Git root override (auto-detected if omitted). */
  root?: string;
})
```

## Component 4: Playwright Fixture

The single integration point for test authors. Composes into existing fixture chains.

### Exports

```typescript
// @soll/playwright

// Primary: fixture mixin for existing chains
export const sollFixtures: Fixtures;

// Convenience: pre-composed test for zero-fixture users
export { test, expect };
```

### Fixture behavior

**Per test — selection:**

1. Call NAPI `getTestChunkEdges` for this test file
2. For valid edges: `soll affected` traversal (chunk → source files → changed files)
3. For stale edges: check annotation `sourceFiles` against changed files (conservative fallback)
4. No edges (new test): always run
5. If not affected → `testInfo.skip('soll: not affected')`

**Per test — recording (if test runs):**

1. Instrument `page.on('response')` to record in-scope URLs
2. Handle popups/new pages via `context.on('page')`
3. On test end: resolve recorded URLs → chunk node paths
4. Call NAPI `writeTestChunkEdge` for each test→chunk relationship, with resolved `sourceFiles` in annotation

### In-scope origin resolution

An origin is in-scope if it belongs to the repository's running services:

1. **localhost / 127.0.0.1 / [::1]** — always in-scope regardless of port
2. **Playwright config** — origins from `baseURL` and `webServer[].url`
3. **Explicit config** — `inScopeOrigins` in fixture config

### HMR URL filtering

URLs matching infrastructure patterns are excluded from recording. Default patterns (from Spike 8):

```
/@vite/**, /@react-refresh, /@id/**, /node_modules/**,
/_next/**, /__nextjs/**, /**/*hot-update*, /favicon.ico
```

### Multi-context handling

| Browser construct | Recording approach |
|-------------------|-------------------|
| Multiple pages in same context | Each page instrumented via `context.on('page')` |
| Multiple browser contexts per test | Each context instrumented independently |
| Popup windows | Caught by `context.on('page')` automatically |
| iframes (same-origin) | Requests go through parent page's instrumentation |
| iframes (cross-origin) | Best-effort in v1 |

### Retry handling

When Playwright retries a test, recorded URLs from all attempts are unioned.

### Configuration

Via fixture option:

```typescript
export const test = base.extend({
  ...sollFixtures,
  sollConfig: [{
    /** Glob patterns for tests that always run regardless of mapping. */
    alwaysRun: [],
    /** File patterns that trigger ALL tests when changed. */
    runAllTriggers: ["playwright.config.*", ".env*"],
    /** Base branch for git diff (auto-detected if omitted). */
    baseBranch: undefined,
    /** Additional in-scope origins for recording. */
    inScopeOrigins: [],
    /** URL patterns for HMR/dev-server infrastructure to ignore. */
    hmrPatterns: undefined, // uses defaults
  }, { option: true }],
});
```

## Selection Flow

Selection uses soll's graph traversal plus edge annotations. No separate algorithm, no separate store.

```
1. Bundler plugin has added chunk nodes + edges to the graph
   (chunk → source files, with chunk content hashes)

2. Fixture reads test→chunk edges from cache
   (keyed by test content hash + chunk content hash)

3. For valid edges (both hashes match):
   soll affected traversal:
     changed source file
       → chunks containing it (reverse edge)
         → tests with valid edges to those chunks

4. For stale edges (chunk content hash changed):
   Conservative fallback:
     changed file ∈ edge annotation sourceFiles → test selected

5. For missing edges (new test):
   Always selected

6. Fixture skips tests not in the affected set
```

### Additional selection rules (handled by the fixture)

- **Test content changed** (hash differs): all edges are stale, test re-runs
- **`alwaysRun` patterns**: always selected
- **`runAllTriggers` patterns**: if any changed file matches, all tests selected
- **First run** (no edges for any test): all tests selected (cold start builds edges)

## Cold Start Behavior

On the very first run (no test→chunk edges exist):
- All tests are selected (nothing to skip)
- Network traffic is recorded for every test
- Test→chunk edges are written with source file annotations
- Second run onwards: edges inform selection, only affected tests re-run

## Edge Cases

### Coverage completeness

| Edge case | Handling |
|-----------|---------|
| New tests | No edges → always run. First run builds edges. |
| Deleted tests | Edges become orphaned, cleaned up by cache GC. |
| Source file renamed | Old source file path in stale edge annotations → conservative selection. Self-heals on re-run. |
| Dynamic `import()` / code splitting | Only loaded chunks get edges. Correct: unloaded code doesn't affect the test. |
| Conditional chunk loading | Edges accumulate over runs (each run adds edges for chunks loaded). |
| Test in multiple Playwright projects | Each project creates separate edges (different test runs may load different chunks). |

### Chunk rebuild behavior

| Scenario | Edge state | Selection behavior |
|----------|-----------|-------------------|
| Rebuild, chunk content unchanged | Valid | Normal traversal, test skipped if source files unchanged |
| Rebuild, chunk content changed (source file modified) | Stale | Annotation fallback → test selected → edge refreshed |
| Rebuild, code splitting changes (different chunks) | Some valid, some stale/missing | Conservative: missing edges mean test may need to run |
| Dev mode HMR | Chunk nodes replaced per HMR update | Same as rebuild — content hash determines edge validity |

### False negatives

| Source | Likelihood | Mitigation |
|--------|-----------|------------|
| Server-side code (API routes, SSR) | Low | Route plugin architecture (from original brief, additive in future plan) |
| Framework-composed files (layouts) | Low | Route plugins add `composed_files` (future plan) |
| Static assets (images, fonts) | Low | Static asset manifest via route plugins (future plan) |
| Inline scripts | Low | Rare in modern apps |

Backend correlation (route manifests, handler mapping) remains additive — it layers on top of this DX without changing the user-facing surface.

## Relationship to Original Brief

This brief supersedes:
- The DX surface (setup ceremony, integration points)
- The data flow architecture (bundler plugins, graph-integrated storage, NAPI boundaries)
- The manifest production mechanism (module graph vs sourcemap parsing)
- The chunk manifest as a separate store (now graph nodes)
- The test mapping as a separate store (now graph edge annotations)

This brief does NOT supersede:
- The core analysis: sourcemap theory, network recording primitives (Spike 1), SSR coverage gaps (Spike 3), route extraction accuracy (Spike 4), diagnostics channel recording (Spike 5)
- The route plugin architecture (Layers 4-5 of the original brief)
- The integration test recorder design (Layer 2b)
- The Cloudflare Workers design (Layer 2c)
- The selection algorithm semantics (union of frontend + backend + static + import graph)

The route plugin system, backend correlation, and integration test recorder from the original brief are additive future plans that plug into this DX without changing the user-facing surface.

## Package Manifest

### TypeScript packages

| Package | Description |
|---------|-------------|
| `@soll/playwright` | Fixture mixin + convenience test export. Playwright-specific wiring. |
| `@soll/vite` | Vite plugin. Extracts chunk → source from module graph, adds chunk nodes to graph. |
| `@soll/webpack` | webpack plugin. Extracts chunk → source from chunkGraph, adds chunk nodes to graph. |
| `@soll/next` | Next.js config wrapper. Injects webpack plugin. |
| `@soll/esbuild` | esbuild plugin. Reformats metafile outputs, adds chunk nodes to graph. |

### Rust additions

| Location | Description |
|----------|-------------|
| `crates/graph/` | Support for annotated nodes (`kind: chunk`), content-hashed edge cache, filtered CLI output |
| `crates/napi/` | New bindings: `clearAnnotatedNodes`, `addAnnotatedNode`, `writeTestChunkEdge`, `getTestChunkEdges` |

## Verification

### Unit tests (TypeScript — Playwright fixture)

| Module | What to verify |
|--------|---------------|
| Fixture | Valid edge → soll affected traversal → correct skip/run decision |
| Fixture | Stale edge (chunk changed) → annotation fallback → test selected |
| Fixture | No edges (new test) → always selected |
| Fixture | Test content changed → all edges stale → test selected |
| Fixture | Recording writes correct test→chunk edges with sourceFiles annotation |
| Fixture | URL → chunk node resolution works |
| Fixture | Page instrumentation records in-scope URLs |
| Fixture | HMR URLs filtered |
| Fixture | Multi-page/popup URLs collected |
| Fixture | Retry URLs unioned |
| Fixture | Config defaults applied correctly |

### Unit tests (TypeScript — bundler plugins)

| Plugin | What to verify |
|--------|---------------|
| Vite | `generateBundle` extracts modules from OutputChunk |
| Vite | `handleHotUpdate` replaces chunk nodes |
| webpack | `chunkGraph.getChunkModules` extraction |
| Next.js | Config wrapper injects webpack plugin |
| esbuild | `metafile.outputs` reformatted correctly |
| All | `clearAnnotatedNodes` + `addAnnotatedNode` called with correct git-root-relative paths and content hashes |

### Unit tests (Rust — graph)

| Module | What to verify |
|--------|---------------|
| Graph | Annotated chunk nodes participate in affected-set traversal |
| Graph | `clearAnnotatedNodes("chunk")` removes only chunk nodes |
| Graph | Default CLI output excludes chunk nodes |
| Graph | `--include-chunks` flag includes chunk nodes in output |
| Edge cache | Edge with matching test hash + chunk hash → valid |
| Edge cache | Edge with different chunk hash → stale, annotation still readable |
| Edge cache | Edge with different test hash → stale |
| Edge cache | No edge → missing |
| Edge cache | Concurrent writes from multiple processes |

### Integration tests

| Scenario | Expected |
|----------|----------|
| Cold start → warm run (Vite) | First run: all tests, edges built. Source change + second run: only affected tests selected. |
| Dev mode (Vite) | HMR rebuild replaces chunk nodes. Edges with unchanged chunk content remain valid. |
| Page object change | Static import graph catches dependent test. |
| New test added | No edges → always selected. |
| Sharded execution | All workers write edges concurrently. No corruption. |
| Test retry | URLs from all attempts unioned in edge annotation. |
| Config trigger | `playwright.config.ts` changed → all tests selected. |
| Rebuild with changed chunk | Chunk content hash changes → stale edge → annotation fallback selects test → re-run refreshes edge. |
| Rebuild with unchanged chunks | Chunk content hash same → edges valid → tests skipped correctly. |
| Code splitting change | New chunk boundaries → some edges stale, some missing → conservative selection → self-heals on re-run. |
| No bundler plugin (fallback) | Manual `soll sourcemap-manifest` adds same chunk nodes. Selection works identically. |
