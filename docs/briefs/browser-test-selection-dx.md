# Brief: Browser Test Selection DX

Revision of the Playwright test selection DX from [`playwright-test-selection.md`](./playwright-test-selection.md). This brief supersedes the DX surface and integration architecture of the original brief. The core analysis (sourcemap theory, network recording primitives, route plugins, spike findings) remains valid — this brief changes **how** the system is presented to users, not **what** it computes.

## Problem

The original brief requires three integration points for Playwright test selection:

1. **Reporter + globalSetup** in `playwright.config.ts`
2. **Per-file import swap** (`@playwright/test` → `@soll/playwright`) in every test file
3. **Explicit CLI command** (`soll sourcemap-manifest --outdir dist/`) between build and test

This is too much ceremony. Jest needs one config line. Bun needs one config line. Playwright should not need three touchpoints plus build orchestration.

Additional DX problems:
- The per-file import swap conflicts with existing fixture chains (most real projects already have custom `test` fixtures)
- The mental model leaks Playwright internals (globalSetup/fixture/reporter cooperation)
- The sourcemap manifest step burdens integrators with build orchestration

## Design Principles

1. **Fixture mixin, not import swap.** Users compose `sollFixtures` into their existing fixture chain. No per-file changes.
2. **No reporter, no globalSetup.** The fixture handles selection, recording, and persistence entirely.
3. **Bundler plugins eliminate build orchestration.** Chunk-to-source mappings are produced as a side effect of the build the user is already running.
4. **Chunks are graph nodes.** Build output chunks are modeled as annotated nodes in soll's existing import graph, with edges to their source files. Selection is just `soll affected` — no separate selection algorithm.
5. **NAPI stays tool-agnostic.** The native layer exposes graph primitives, not Playwright-specific methods.
6. **Binary stores for performance.** The test mapping uses an opaque binary format managed by Rust via NAPI.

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
  ├─ hooks into module graph          ├─ resolve recorded URLs → chunk nodes
  │  (not sourcemaps)                 ├─ NAPI: soll affected (graph traversal)
  │                                   ├─ skip unaffected (testInfo.skip)
  ├─ NAPI: add chunk nodes + edges    ├─ record URLs (page.on('response'))
  │  to soll's import graph           └─ NAPI: append test mapping
  │                                        (test → recorded URLs)
  └─ full replacement on each build
```

### Key insight: chunks as graph nodes

Instead of a separate chunk manifest store, build output chunks become annotated nodes in soll's existing import graph:

```
dist/assets/checkout-a1b2.js [kind: chunk]
  → src/pages/checkout.tsx
  → src/components/CheckoutForm.tsx
  → src/lib/cart.ts

e2e/checkout.spec.ts [kind: test]
  → dist/assets/checkout-a1b2.js [kind: chunk]  (edge from test mapping)
```

Selection is just the existing affected-set BFS: changed source file → chunks containing it (reverse edge) → tests that loaded those chunks (reverse edge). No separate `getAffectedTests` computation needed.

**Full replacement on rebuild.** Bundler plugins replace all chunk nodes and edges on every build. There is no reliable way to hash a build to detect whether output changed — chunk hashes change, code splitting decisions change, tree-shaking boundaries shift. The plugin clears all chunk-annotated nodes and writes the new set. This is correct by construction.

## Component 1: Chunk Nodes in the Import Graph

Build output chunks are modeled as nodes in soll's import graph with `kind: chunk` annotation. Each chunk node has edges to the source files compiled into it.

### Node model

| Field | Description |
|-------|-------------|
| Path | Git-root-relative chunk path (e.g., `dist/assets/checkout-a1b2.js`) |
| Kind | `chunk` — distinguishes from source file nodes |
| Edges | Directed edges to each source file in the chunk |

### Graph behavior

- **`soll affected --changed src/cart.ts`** walks reverse edges through chunk nodes to find affected tests. Chunk nodes are intermediate — they participate in traversal but are not themselves "affected" in the user-facing sense.
- **`soll inspect dist/assets/checkout-a1b2.js`** shows the source files in the chunk.
- **Default CLI output excludes chunk nodes.** They are build artifacts, not source files. An opt-in flag (e.g., `--include-chunks`) reveals them for debugging.

### NAPI surface

Uses existing graph mutation primitives. The bundler plugin:
1. Clears all nodes with `kind: chunk` annotation
2. Adds new chunk nodes with edges to source files
3. This is a full replacement — no diffing, no incremental update

```typescript
// Existing NAPI (or minimal extensions)
clearAnnotatedNodes(root: string, kind: string): void
addAnnotatedNode(root: string, path: string, kind: string, edges: string[]): void
```

### Producers

| Producer | Data source | When |
|----------|-------------|------|
| Bundler plugins (`@soll/vite`, etc.) | Module graph API | Build completion / HMR rebuild |
| Rust sourcemap scanner (`crates/sourcemap/`) | `.map` files on disk | CLI fallback: `soll sourcemap-manifest` |

The bundler plugin path uses the module graph, which is:
- Always available (no "enable sourcemaps" config requirement)
- More direct than sourcemaps (chunk → modules, not chunk → sourcemap → sources[])
- Available in both build and dev server mode

The Rust scanner path parses sourcemaps and is the fallback for users who cannot or choose not to add a bundler plugin.

## Component 2: Bundler Plugins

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

## Component 3: Playwright Fixture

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

**Per test — delegate to NAPI:**

1. Load test mapping (binary store) → resolve recorded URLs to chunk node paths
2. Add test → chunk edges to the graph (from mapping data)
3. Call `soll affected` via NAPI — the graph traversal handles selection (soll's caches handle performance)
4. If test not affected → `testInfo.skip('soll: not affected')`
5. If running: instrument `page.on('response')` to record in-scope URLs
6. Handle popups/new pages via `context.on('page')`
7. On test end: call NAPI `appendTestMapping` with recorded URLs

**The fixture has no selection algorithm.** It resolves URLs to graph node paths, adds edges, and delegates selection to `soll affected`. It is a thin TypeScript shell responsible only for Playwright-specific concerns: page instrumentation, `testInfo.skip`, URL recording.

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
    /** Path to test mapping store (auto-detected if omitted). */
    mappingPath: undefined, // default: .soll/playwright/mapping
  }, { option: true }],
});
```

## Component 4: Binary Test Mapping Store

Maps test identifiers to the URLs they loaded during execution. Used to reconstruct test → chunk edges in the graph on subsequent runs.

Tool-agnostic — works for any recording-based test adapter (Playwright, Cypress, future adapters).

### Data model

Each entry records what a single test loaded:

| Field | Type | Description |
|-------|------|-------------|
| `key` | `String` | Composite key: `${testPath}::${project}` |
| `testContentHash` | `String` | Content hash of the test file at recording time |
| `updatedAt` | `String` | ISO-8601 timestamp of last update |
| `recordedUrls` | `Vec<String>` | Origin-stripped URLs recorded during the test |

Note: the mapping stores **URLs**, not resolved source files. Resolution from URL → chunk node path happens at query time using the current graph state. This means the mapping remains valid across rebuilds where chunk hashes change — the fixture re-resolves URLs against the current chunk nodes.

### Storage format

Opaque binary file. Length-prefixed postcard-serialized records, append-only.

```
[u32 LE record length][postcard-serialized MappingEntry]
[u32 LE record length][postcard-serialized MappingEntry]
...
```

### Concurrency

- `appendTestMapping` uses `O_APPEND` — atomic for writes under PIPE_BUF (~4KB). A single mapping entry fits easily.
- Multiple Playwright workers append concurrently to the same file, no coordination needed.
- No worker fragments. No merge step.

### Compaction

At run start, the fixture calls `compactTestMapping`:
1. Read all records
2. Deduplicate: last-write-wins per key
3. Prune: drop entries for tests no longer in the suite
4. Rewrite the file

This is the only operation that truncates — workers only ever append.

### NAPI surface

```typescript
appendTestMapping(storePath: string, key: string, entry: {
  testContentHash: string;
  recordedUrls: string[];
}): void

loadTestMapping(storePath: string): Map<string, MappingEntry>

compactTestMapping(storePath: string, currentTestKeys: string[]): void
```

## Component 5: Rust Sourcemap Scanner (Fallback)

For users who cannot add a bundler plugin. Scans a build output directory for `.map` files, parses `sources[]` arrays, and adds the same chunk nodes + edges to the graph.

```bash
soll sourcemap-manifest --outdir dist/
```

This produces the same graph state as a bundler plugin would — chunk nodes with edges to source files. The only difference is the data source (sourcemap `sources[]` arrays instead of the bundler's module graph).

## Selection Flow

Selection uses soll's existing affected-set computation. No separate algorithm.

```
1. Bundler plugin has added chunk nodes + edges to the graph
   (chunk → source files)

2. Fixture loads test mapping, resolves URLs → chunk node paths,
   adds test → chunk edges to the graph

3. soll affected --changed <files> traverses:
   changed source file
     → chunks containing it (reverse edge)
       → tests that loaded those chunks (reverse edge)

4. Fixture skips tests not in the affected set
```

### Additional selection rules (handled by the fixture, not the graph)

- **New tests** (not in mapping): always selected
- **Test content changed** (hash differs from `testContentHash`): always selected
- **`alwaysRun` patterns**: always selected
- **`runAllTriggers` patterns**: if any changed file matches, all tests selected
- **First run** (no mapping): all tests selected (cold start builds the mapping)

## Cold Start Behavior

On the very first run (no mapping store exists):
- All tests are selected (nothing to skip)
- Network traffic is recorded for every test
- Mapping store is built from recorded URLs
- Second run onwards: URLs resolved to chunk nodes, graph traversal skips unaffected tests

## Edge Cases

### Coverage completeness

| Edge case | Handling |
|-----------|---------|
| New tests | Always run. First run builds mapping. |
| Deleted tests | Pruned during compaction. |
| Source file renamed | Old path won't match. Self-heals on next run when test re-runs. |
| Dynamic `import()` / code splitting | Only loaded chunks recorded. Correct: unloaded code doesn't affect the test. |
| Conditional chunk loading | Mapping grows over multiple runs (append-only). |
| Test in multiple Playwright projects | Each project has its own mapping entry. Union across projects for selection. |

### Bundler concerns

| Edge case | Handling |
|-----------|---------|
| Vite dev mode (unbundled ESM) | Module graph still available via `server.moduleGraph`. |
| HMR artifacts | Filtered via `hmrPatterns` config. |
| CSS modules / Tailwind | Tracked via module graph (bundler knows CSS → source mapping). |
| Chunk hash changes between builds | Chunk nodes fully replaced on rebuild. Test mapping stores URLs, re-resolved against new chunks. |
| Rebuild changes code splitting boundaries | Full replacement — new chunk nodes reflect new boundaries. |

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
- The data flow architecture (bundler plugins, graph integration, NAPI boundaries)
- The manifest production mechanism (module graph vs sourcemap parsing)
- The chunk manifest as a separate store (now graph nodes)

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
| `crates/graph/` | Support for annotated nodes (`kind: chunk`) and filtered CLI output |
| `crates/store/` (or new module) | Binary test mapping store: append-only, length-prefixed postcard records |
| `crates/sourcemap/` | Sourcemap scanner (fallback path, unchanged from Plan 1) |
| `crates/napi/` | New bindings: `clearAnnotatedNodes`, `addAnnotatedNode`, test mapping I/O |

## Verification

### Unit tests (TypeScript — Playwright fixture)

| Module | What to verify |
|--------|---------------|
| Fixture | URL → chunk node resolution works with current graph state |
| Fixture | Test → chunk edges added to graph correctly |
| Fixture | Skip decision from `soll affected` applied correctly |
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
| All | `clearAnnotatedNodes` + `addAnnotatedNode` called with correct git-root-relative paths |

### Unit tests (Rust — graph + stores)

| Module | What to verify |
|--------|---------------|
| Graph | Annotated chunk nodes participate in affected-set traversal |
| Graph | `clearAnnotatedNodes("chunk")` removes only chunk nodes |
| Graph | Default CLI output excludes chunk nodes |
| Graph | `--include-chunks` flag includes chunk nodes in output |
| Test mapping | Append + load deduplicates (last-write-wins) |
| Test mapping | Concurrent appends produce valid file |
| Test mapping | Compaction prunes deleted tests |
| Test mapping | Compaction deduplicates |

### Integration tests

| Scenario | Expected |
|----------|----------|
| Cold start → warm run (Vite) | First run: all tests, mapping built. Source change + second run: only affected tests selected. |
| Dev mode (Vite) | HMR rebuild replaces chunk nodes. Selection reflects latest state. |
| Page object change | Static import graph catches dependent test. |
| New test added | Always selected (not in mapping). |
| Sharded execution | All workers append to same mapping file. No merge step. |
| Test retry | URLs from all attempts unioned in mapping. |
| Config trigger | `playwright.config.ts` changed → all tests selected. |
| Rebuild with new chunk hashes | Chunk nodes replaced. URLs re-resolved against new nodes. Selection still correct. |
| No bundler plugin (fallback) | `soll sourcemap-manifest` adds same chunk nodes to graph. Selection works identically. |
