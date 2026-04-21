# Plan: Write Playwright Test Selection Brief

## Context

Feature brief for E2E test selection via Playwright, using sourcemap-derived chunk manifests and network traffic recording.

## Deliverable

Write `docs/briefs/playwright-test-selection.md` with the content below.

## Key design decisions (from Q&A)

| Decision | Choice |
|---|---|
| Runtime | Pure TypeScript package (`packages/playwright/`) |
| Integration | globalSetup (napi) + auto-fixture (`test.extend`) + reporter. One `import { test }` change per test file. CLI file-filter available as zero-change fallback. (Spike 1: SPIKE-002 ruled out reporter-only, SPIKE-004/005/009 validated fixture path) |
| Server coverage | Route plugin architecture: per-framework fact collectors + reducers in Rust |
| Backend stacks | Filesystem-routed Node.js (Next.js, Remix, SvelteKit) + explicit-routed Node.js (Express, Fastify, Hono, itty-router, Cloudflare Workers) |
| Route plugin config | Auto-detect when no `[routes]` in soll.toml; explicit plugin list when configured |
| Route extraction model | Fact collector (per-file, parallelizable) → reducer (entry-point traversal, prefix accumulation) |
| Static assets | URL path → file in framework-conventional static directory (public/, static/) |
| Request recording | All in-scope requests (localhost always in-scope; additional origins via Playwright config baseURL, `webServer` entries, and explicit config); cross-origin requests not recorded |
| Unmapped routes | Diagnostic emitted; test conservatively selected when files referenced by `ROUTE_DYNAMIC` / `ROUTE_PARTIAL` / unresolved route diagnostics change |
| Framework | Framework-agnostic (any bundler with sourcemaps) |
| Reporter model | Always-on hybrid (every run records + selects) |
| Primary mapping | Bundler sourcemap manifest (chunk→source, complete when sourcemaps are present and correct) |
| Secondary mapping | V8 coverage refinement (deferred to v2) |
| Recording primitive | `page.on('response')` URL-only observation. No response body access needed — sourcemaps resolved from filesystem post-test. Cross-browser, zero perturbation. (Spike 1: SPIKE-006/007/010) |
| Pruning | Replace-on-run, prune-on-delete. Content-hash tracking for debugging/freshness only |
| Sharding | Append-only store, union on read |
| Changed files | Auto-detect from git |
| Staleness | No run-all fallback; always select |
| Cold start | First run = full run, builds mapping |
| Uncovered files | Zero tests selected (accept gap) |
| Mapping key | Test file + Playwright project name (different projects may load different chunks/routes) |
| Route coverage | All HTTP-handled routes: document/page routes, API routes, server loaders/actions — not just API endpoints |
| Cache | Separate .soll/playwright/ directory, machine-agnostic, origin-stripped paths |
| Productive limitation | Sourcemaps must be enabled |
| Integration test recording | Dual `diagnostics_channel` subscription: `undici:request:create` for `fetch()` + `http.client.request.start` for legacy `http.request()`. One `setupFiles` entry, zero test code changes. Bun: `globalThis.fetch` wrapper via `--preload`. Node 22+ minimum. (Spike 5: EXP-01/02/03/04/05) |

---

# Brief: Playwright Test Selection via Sourcemap Manifests and Network Recording

## Problem Statement

Soll's Jest adapter works because Jest tests directly `import` application source files, creating static edges in the import graph. A change to `src/utils/format.ts` produces a path in the DAG to `format.test.ts`, and the affected-set BFS finds it.

Playwright E2E tests have no such static relationship. A test file like `e2e/checkout.spec.ts` imports only Playwright APIs and page-object helpers — never application source code. It interacts with the application through HTTP requests to a running dev server that serves bundled output. The import graph between `e2e/checkout.spec.ts` and `src/components/CheckoutForm.tsx` is empty.

Without additional information, the static-only approach yields two wrong outcomes for Playwright:
- **Run none**: no import edge exists, so no Playwright test appears in the affected set
- **Run all**: treat all Playwright tests as unresolvable and always run them (safe but defeats the purpose)

## Key Insight: Bundlers Already Know the Answer

Bundlers (Vite, webpack, esbuild, turbopack) produce **sourcemaps** alongside every output chunk. Each sourcemap contains a `sources[]` array — the complete list of original source files that were compiled into that chunk. This is a **deterministic, complete, static mapping** from output chunk → source files.

If we combine this with a record of which chunks each test loaded (via network interception), we get:

```
source file → [chunks containing it] → [tests that loaded those chunks]
```

This mapping is **complete when sourcemaps are present and correct**: if a source file is in a chunk, and a test loads that chunk, the test depends on that file. No runtime profiling needed. No non-determinism. Works in all browsers.

**The productive limitation**: sourcemaps must be enabled for the build that serves E2E tests. This is already good practice for debugging, error tracking, and performance profiling.

## Desired Outcome

### Setup (one-time)

```typescript
// playwright.config.ts — add reporter + globalSetup
import { defineConfig } from "@playwright/test";

export default defineConfig({
  reporter: [
    ["html"],
    ["@soll/playwright/reporter"],
  ],
  globalSetup: "@soll/playwright/setup",
});
```

```typescript
// Each test file — change import (one-time mechanical change, automatable via codemod)
// Before:
import { test, expect } from "@playwright/test";
// After:
import { test, expect } from "@soll/playwright";
```

No bundler plugins. No additional build steps. No CLI wrapper required.

### First run (cold start — full run, builds mapping)

```bash
npx playwright test
# All tests run. Reporter records network traffic.
# Sourcemaps parsed. Mapping built and written to .soll/playwright/mapping.json
```

### Subsequent runs (always-on selection + recording)

```bash
npx playwright test
# Reporter auto-detects changed files from git.
# Unaffected tests are skipped.
# Affected tests run AND their traffic is recorded (mapping stays fresh).
```

### Selection output (JSON mode)

```json
{
  "selectedTests": ["e2e/checkout.spec.ts", "e2e/visual-regression.spec.ts"],
  "skippedTests": ["e2e/login.spec.ts", "e2e/admin.spec.ts"],
  "newTests": ["e2e/new-feature.spec.ts"],
  "unmappedTests": []
}
```

## Architecture

```
STATIC ANALYSIS (deterministic)
=================================

  A. Sourcemap Manifest (frontend: chunk → source files)
  -------------------------------------------------------
  Bundler (Vite, webpack, etc.) produces:
    assets/checkout-a1b2.js   + checkout-a1b2.js.map
    assets/vendor-c3d4.js     + vendor-c3d4.js.map
    assets/main-e5f6.css      + main-e5f6.css.map (if CSS sourcemaps enabled)
        |
        v
  Sourcemap Parser (@jridgewell/trace-mapping)
    Parse .map files → extract sources[] array per chunk
        |
        v
  Chunk Manifest (deterministic mapping)
    {
      "assets/checkout-a1b2.js": [
        "src/pages/checkout.tsx",
        "src/components/CheckoutForm.tsx",
        "src/lib/cart.ts"
      ]
    }

  B. Route Manifest (backend + document: URL pattern → handler file)
  -------------------------------------------------------------------
  Soll route plugins (Rust crates per framework):
    Fact collector: extract route patterns per file (tree-sitter / filesystem)
    Reducer: traverse from entry point, accumulate prefixes, assemble manifest
        |
        v
  Route Manifest (deterministic mapping)
    {
      "GET /checkout":       "app/checkout/page.tsx",      // document route
      "GET /api/orders":     "src/api/orders.ts",          // API route
      "POST /api/orders":    "src/api/orders.ts",          // API route
      "GET /api/orders/:id": "src/api/orders/[id].ts"      // API route
    }
    + Static dir mappings: "/" → "public/"

  NOTE: Document routes are critical for server-side coverage.
  Client sourcemaps alone miss server-only code (Remix loaders,
  Next.js Server Components, server-only imports). Route plugins
  must map document navigations (GET /checkout) to route modules
  so soll's import graph can compute transitive server-side deps.

  C. Import Graph (transitive closure for handler dependencies)
  ---------------------------------------------------------------
  Soll import graph (existing):
    src/api/orders.ts → src/lib/db.ts → src/lib/connection.ts
    Handler file change OR any transitive dependency change → test affected


TEST TIME (per-test network recording)
========================================

  Playwright test runs
        |
        v
  Recording instrumentation (all in-scope requests)
    Out-of-scope requests: not recorded (outside repo boundary)
    localhost always in-scope; additional origins from Playwright config + explicit config
    Record every in-scope URL (origin-stripped path) + content type + body per test
        |
        v
  Per-test request log (classified)
    {
      "e2e/checkout.spec.ts": {
        "frontendAssets": [
          "http://localhost:3000/assets/checkout-a1b2.js",
          "http://localhost:3000/assets/main-e5f6.css"
        ],
        "apiCalls": [
          "GET http://localhost:3000/api/orders",
          "POST http://localhost:3000/api/orders"
        ],
        "staticAssets": [
          "http://localhost:3000/images/logo.png"
        ],
        "unmapped": [
          "POST http://localhost:3000/webhook"  // ROUTE_UNMAPPED diagnostic
        ]
      }
    }


SELECTION (per CI/local run)
==============================

  Changed files (auto-detected from git)
    e.g., src/lib/cart.ts, src/api/orders.ts, public/images/logo.png
        |
        v
  Reverse lookup across all three manifests:
    1. Sourcemap: changed source → tests that loaded chunks containing it
    2. Route: changed handler (or transitive dep) → tests that hit matching routes
    3. Static: changed public/ file → tests that loaded that asset URL
        |
        v
  Union with static graph results (test infrastructure changes)
    page objects, fixtures, helpers → existing soll import graph
        |
        v
  Conservative additions:
    - Tests with unmapped route hits + any unmapped backend file changed
    - New tests (not in mapping)
    - Tests whose own content changed
        |
        v
  Selected tests: [e2e/checkout.spec.ts]
  Skipped tests: [e2e/login.spec.ts, e2e/admin.spec.ts]
```

## Package Structure

New TypeScript package: `@soll/playwright` at `packages/playwright/`.

```
packages/playwright/
  package.json
  README.md
  tsconfig.json
  src/
    index.ts                # public API exports
    types.ts                # shared type definitions
    reporter.ts             # Playwright Reporter (always-on: record + select)
    network-collector.ts    # page.route() interception, per-test URL recording
    sourcemap-resolver.ts   # .map parsing → chunk-to-source manifest
    mapping-store.ts        # append-only read/write of test→file mapping
    selector.ts             # selection logic (manifest + static graph)
    path-utils.ts           # URL→chunk, path normalization, git-relative
```

Dependencies:
- `@soll/native` (workspace) — static import graph, git operations
- `@jridgewell/trace-mapping` — sourcemap parsing
- `@playwright/test` (peer) — Reporter interface, route API

## Layer 1: Sourcemap Manifest (chunk → source files)

### Algorithm

Given build output with sourcemaps:

```
For each script URL recorded during test execution:
  1. Determine the sourcemap location:
     a. If the URL was intercepted via page.route(), fetch the response body
     b. Scan last 5 lines for //# sourceMappingURL=<ref>
     c. If data URI: decode inline base64 JSON
     d. If relative URL: resolve against script URL, fetch .map file
     e. If absent: try <script-url>.map by convention
     f. If still absent: URL-based heuristic fallback (see below)
  2. Parse sourcemap via @jridgewell/trace-mapping
  3. Extract sources[] array:
     a. Strip protocol prefixes (webpack://, vite://, file://)
     b. Resolve relative to sourceRoot (if present) and sourcemap location
     c. Normalize to git-root-relative paths
     d. Filter: remove paths outside git root (node_modules, virtual modules)
  4. Cache the parsed manifest keyed by script URL content hash
     (same chunk content = same sources, no need to re-parse)
  5. Handle chained sourcemaps:
     - If a source in sources[] itself has a sourcemap reference
     - Follow recursively, max depth 5
     - Final leaf sources are the original files
```

### URL-based heuristic fallback (no sourcemap)

When no sourcemap is found, attempt direct URL-to-path mapping:

```
http://localhost:3000/src/App.tsx  →  src/App.tsx
```

This works in Vite dev mode where files are served unbundled. For bundled builds without sourcemaps, the test is marked as "partially unresolvable" — its chunk-level mapping is incomplete. A diagnostic is emitted recommending sourcemaps be enabled.

### Sourcemap edge cases

| Scenario | Handling |
|---|---|
| Inline sourcemaps (data URIs) | Decode base64 JSON. Common in Vite dev mode. |
| External .map files | Fetch via same origin + `.map` suffix. |
| Chained sourcemaps (TS→bundler→minifier) | Recursive resolution, max depth 5. |
| Missing sourcemaps | URL heuristic fallback. If that fails, test is "unresolvable" for that chunk. Diagnostic emitted. |
| `sourceRoot` variations | Absolute: use as-is. Relative: resolve against .map location. Absent: use .map directory. |
| `webpack://` protocol in sources | Strip `webpack://[package-name]/`, resolve remainder against project root. |
| `vite://` or custom protocols | Strip protocol prefix, resolve against project root. |
| Sources outside project root | Filter out (node_modules, virtual modules, compiler-generated). |
| Vite dev mode (unbundled ESM) | Each source served directly. URL heuristic works without .map files. Sourcemap is trivial 1:1. |
| Production builds (bundled chunks) | Multiple sources per chunk. Full sourcemap resolution required. |
| HMR wrapper code in dev mode | Filter: ignore sources resolving to HMR runtime paths (`/@vite/client`, `hmr.ts`). |
| `eval()` / `new Function()` | No URL, no sourcemap. Invisible to network interception. Ignored. |
| CSS sourcemaps | Same resolution algorithm. `sources[]` in CSS .map files lists the original .css/.scss/.less files. |

### Path normalization

All resolved source paths normalized to git-root-relative format (consistent with Soll core):

```typescript
function normalizeToGitRelative(resolved: string, gitRoot: string): string | null {
  const absolute = path.resolve(resolved);
  if (!absolute.startsWith(gitRoot + path.sep) && absolute !== gitRoot) return null;
  return path.relative(gitRoot, absolute).split(path.sep).join("/");
}
```

## Layer 2: Network Traffic Recording (test → chunks loaded)

### page.route() interception

The auto-fixture instruments pages with `page.on('response')` for URL-only observation. This works in **all browsers** (Chromium, Firefox, WebKit) — no CDP required, zero perturbation. (Spike 1: SPIKE-006/010)

Out-of-scope (external) requests are not recorded — they are outside the repo boundary and cannot be mapped to source files. The code that initiates external calls is already tracked via the sourcemap manifest and import graph.

### In-scope origin resolution

An origin is considered in-scope if it belongs to the repository's running services. The adapter resolves in-scope origins from three sources, in order:

1. **localhost / 127.0.0.1 / [::1]** — always in-scope regardless of port. This covers the common monorepo pattern where frontend runs on `:3000` and backend API on `:4000`.
2. **Playwright config** — origins derived from `baseURL` and `webServer[].url` entries. These are already declared by the user and reliably identify the app's running services.
3. **Explicit config** — additional origins via `inScopeOrigins` in the reporter config, for cases where services run on non-localhost hosts (e.g., Docker containers, custom hostnames).

```typescript
function resolveInScopeOrigins(
  config: FullConfig,
  reporterConfig: SollPlaywrightConfig,
): Set<string> {
  const origins = new Set<string>();

  // 1. localhost is always in-scope (any port)
  // Handled in isInScope() — any localhost/127.0.0.1/[::1] URL passes

  // 2. Playwright config: baseURL
  if (config.projects) {
    for (const project of config.projects) {
      if (project.use?.baseURL) {
        origins.add(new URL(project.use.baseURL).origin);
      }
    }
  }

  // 2. Playwright config: webServer URLs
  const webServers = Array.isArray(config.webServer)
    ? config.webServer
    : config.webServer ? [config.webServer] : [];
  for (const ws of webServers) {
    if (ws.url) origins.add(new URL(ws.url).origin);
  }

  // 3. Explicit config
  for (const origin of reporterConfig.inScopeOrigins ?? []) {
    origins.add(new URL(origin).origin);
  }

  return origins;
}

function isInScope(url: string, inScopeOrigins: Set<string>): boolean {
  const parsed = new URL(url);
  // localhost / 127.0.0.1 / [::1] always in-scope
  if (["localhost", "127.0.0.1", "[::1]"].includes(parsed.hostname)) return true;
  return inScopeOrigins.has(parsed.origin);
}
```

### Recording mechanism (validated by Spike 1)

`page.on('response')` URL-only observation. Pure observation, zero perturbation, works in all browsers (Chromium, Firefox, WebKit). Response body access is **not needed** during tests — sourcemap resolution happens post-test from build output on disk.

```typescript
async function instrumentPage(page: Page, inScopeOrigins: Set<string>, collector: NetworkCollector): Promise<void> {
  page.on('response', (response) => {
    const url = response.url();
    if (isInScope(url, inScopeOrigins)) {
      collector.record(url, response.request().resourceType());
    }
  });
}
```

**Data flow**: The auto-fixture records URLs per test, then attaches them as JSON via `testInfo.attach('_soll-recording', ...)`. The reporter reads `result.attachments` in `onTestEnd`. No cross-test contamination. (Spike 1: SPIKE-008)

| Aspect | Choice | Evidence |
|---|---|---|
| Recording primitive | `page.on('response')` URL-only | SPIKE-006, SPIKE-010 |
| Body access | Not needed during tests | SPIKE-007 (filesystem resolution) |
| Cross-browser | Chromium, Firefox, WebKit | SPIKE-010 |
| Behavioral impact | Zero perturbation | SPIKE-006 |
| Streaming/SSE | URLs captured; WebSocket frames not captured (v1 limitation) | SPIKE-006 |

### Multi-context handling

| Browser construct | Recording approach |
|---|---|
| Multiple pages in same context | Each page instrumented via `context.on('page')` listener |
| Multiple browser contexts per test | Each context instrumented independently |
| iframes (same-origin) | Requests go through parent page's instrumentation |
| iframes (cross-origin) | Separate page context, needs its own instrumentation. Best-effort in v1. |
| Popup windows | Caught by `context.on('page')` listener automatically |
| Web Workers | Worker script URL recorded if loaded via interceptable request. Import scripts within workers are NOT intercepted. v1 limitation. |
| Service Workers | Out of scope v1 |

### Handling retries

When Playwright retries a test (on failure), network traffic from ALL attempts is unioned. A retry may load different chunks (e.g., due to server-side caching differences), and the union captures the broadest possible mapping.

## Layer 2b: Node.js Integration Test Recording (Jest / Vitest / Bun)

Integration tests (Jest, Vitest, Bun) that `fetch()` against a running or mocked server have the same gap as Playwright tests: no static import edge from test file to handler code. Unlike Playwright, these tests run in Node.js — there are no browser chunks or sourcemaps involved. The entire mapping reduces to: recorded HTTP request → route manifest → handler file → soll import graph → transitive deps.

### Recording primitive: `diagnostics_channel` (validated by Spike 5)

Dual `diagnostics_channel` subscription for complete HTTP coverage. **Minimum supported Node.js version: 22.**

**Critical**: `fetch()` fires ONLY `undici:request:create`, NOT `http.*` channels. Legacy `http.request()` fires ONLY `http.*` channels, NOT undici channels. Both subscriptions are required. (Spike 5: EXP-01, EXP-02)

```typescript
import { subscribe } from 'node:diagnostics_channel';

// Covers fetch(), undici.request()
subscribe('undici:request:create', ({ request }) => {
  // request.origin: "http://localhost:3000"
  // request.method: "GET"
  // request.path: "/api/orders"
});

// Covers http.request(), http.get(), axios, got, supertest, node-fetch v2
// NOTE: use http.client.request.start, NOT .created (both fire; .start avoids double-counting)
subscribe('http.client.request.start', ({ request }) => {
  // request.method: "GET"
  // request.path: "/api/orders"
  // request.host: "localhost" (hostname only — port must be reconstructed)
});
```

| Layer | Mechanism | Coverage | Evidence |
|---|---|---|---|
| `undici` diagnostics channel | Built-in, passive (Node 22+) | `fetch()`, `undici.request()` | Spike 5: EXP-01 |
| `http`/`https` diagnostics channel | Built-in, passive (Node 22+) | `http.request()`, `https.request()` | Spike 5: EXP-02 |
| Bun fetch wrapper | `globalThis.fetch` monkey-patch via `--preload` or `setupFiles` | `fetch()` in Bun (no `diagnostics_channel` support) | Spike 5: EXP-04 |

### Integration: one config line, zero test code changes

Same model as the Playwright reporter — a config addition, not a test code change:

```typescript
// vitest.config.ts
export default defineConfig({
  test: {
    setupFiles: ['@soll/recorder'],
  },
});

// jest.config.ts — use setupFilesAfterEnv, NOT setupFiles (Spike 6)
export default {
  setupFilesAfterEnv: ['@soll/recorder'],
};
```

Or zero config via CLI flag:

```bash
node --import @soll/recorder ./node_modules/.bin/vitest
```

### Test ↔ request association (validated by Spike 5)

Each test file runs in its own worker (Vitest worker threads / Jest workers). The recorder subscribes to diagnostics channels within the worker process, so all requests are naturally scoped to the current test file. File-level granularity is sufficient since soll's affected-set computation works at the file level.

**Worker isolation confirmed**: Spike 5 EXP-03 validated zero cross-contamination between Vitest worker threads — test-a recorded only its own requests, test-b recorded only its own requests, even with the same PID (thread pool).

**Test file identification**:
- **Vitest**: `__vitest_worker__.filepath` (internal API, works in Vitest 3.x). (Spike 5: EXP-05)
- **Jest**: `expect.getState().testPath` via `setupFilesAfterEnv` (not `setupFilesAfterFramework` — that key does not exist in Jest). Jest re-evaluates setup modules for each test file, so per-file isolation is natural even on the same worker. (Spike 6)

### Differences from Playwright recording

| Aspect | Playwright | Node.js integration tests |
|---|---|---|
| Recording primitive | `page.on('response')` / `page.route()` | `diagnostics_channel` (undici + http) |
| Sourcemap relevance | High — browser loads bundled chunks | None — no browser, no chunks |
| Primary mapping | Sourcemap manifest + route manifest | Route manifest only |
| Static asset tracking | Yes (browser loads images/fonts/CSS) | Rarely relevant (no browser rendering) |
| Scope identification | In-scope origins from Playwright config | In-scope origins from explicit config |
| Test isolation | Per-page (Playwright manages) | Per-worker (test runner manages) |

### Mapping and selection

The recorder writes to `.soll/recorder/mapping.json` using the same `MappingFile` schema as the Playwright adapter (minus sourcemap-derived `sourceFiles` — only `routeHandlerFiles` and `apiRequests` are populated). The selection engine is shared: route manifest + import graph transitive closure.

**Selection mechanism for Jest/Vitest** differs from Playwright because these runners don't have a globalSetup→fixture→skip pipeline:

1. **Primary approach: CLI file filter** — `@soll/recorder` exports a `select` command that computes the affected integration test set and outputs file paths. The test runner receives these as positional arguments:
   ```bash
   # Vitest
   npx vitest $(npx soll-recorder select)
   # Jest
   npx jest $(npx soll-recorder select)
   ```
   This is the same pattern as Playwright's Path A (CLI file filter). New tests (not in mapping) are always included in the output.

2. **Fallback: `describe.skip` from setupFile** — For users who can't modify their CI command, the recorder's setupFile can call `describe.skip()` at the suite level for unaffected tests. This is less clean than the CLI approach (tests still appear in output as "skipped") but requires zero CI changes.

**New test handling**: Both approaches use the shared `selectTests` function which includes `!mappedTests.has(rel)` — any test file not in the mapping store is unconditionally selected. First run = full run (cold start), which builds the mapping for subsequent selection.

### Bun compatibility (validated by Spike 5)

Bun does not use undici and does not support `diagnostics_channel` for HTTP. Recording in Bun uses a `globalThis.fetch` wrapper injected via `--preload` or `setupFiles`. Spike 5 EXP-04 confirmed: wrapper captured all 3 requests, response status/body/headers all preserved through the wrapper, zero perturbation. Trade-off: this is a monkey-patch that could conflict with other tools that replace `globalThis.fetch`.

## Layer 2c: Cloudflare Workers Test Selection (Miniflare / Vitest Pool)

Cloudflare Workers tested via Miniflare or `@cloudflare/vitest-pool-workers` have the same structural gap as Playwright and integration tests: no static import from test to worker source. The test calls `worker.dispatchFetch(url)` (Miniflare) or `exports.default.fetch(url)` (Vitest pool), which are in-process API calls — no real HTTP, no `diagnostics_channel`, no `page.on('response')`.

### Design: fully static, no runtime instrumentation

Unlike the Playwright and Node.js integration test adapters, the Workers adapter uses **pure static analysis** on test files and build artifacts. No recording, no mapping store, no setupFiles.

```
STATIC ANALYSIS
=================

  A. Worker entry point discovery (per test file)
  -------------------------------------------------
  Fact collector: MiniflareWorkerRef
    Detects `new Miniflare({ scriptPath: "path/to/worker.js" })`
    or `new Miniflare({ modules: [{ path: "path/to/worker.js" }] })`
    Extracts the build output path as a string literal.
        |
        v
  If string literal: resolve path relative to test file
  If computed/dynamic: emit MINIFLARE_DYNAMIC_PATH diagnostic

  B. Sourcemap-based source file extraction
  -------------------------------------------
  Given the build output path from (A):
    Parse <output>.map (sourcemap produced by wrangler build)
    Extract sources[] array
    Filter out node_modules/ paths
    Remaining paths = worker's source files
        |
        v
  Worker source set: { src/index.ts, src/routes/orders.ts, src/lib/db.ts }

  C. Route-level refinement (optional, uses existing route plugins)
  -------------------------------------------------------------------
  If route plugins are configured (itty-router, Hono):
    Run route fact collector + reducer on the worker source
    Produces URL pattern → handler file mapping
    soll import graph gives transitive closure per handler
        |
        v
  Per-route file sets (finer than per-worker)

  D. Vitest pool: direct import path (no build artifacts needed)
  ---------------------------------------------------------------
  For tests using `import worker from "../src/index"`:
    soll's existing import graph resolves the full transitive closure
    No sourcemap parsing needed — the import IS the edge
    Works out of the box with zero configuration


SELECTION
===========

  Changed files (auto-detected from git)
      |
      v
  For each test file T:
    If T has MiniflareWorkerRef → worker W:
      If changed file ∈ W's source set → select T
      (With route plugins: if changed file ∈ handler H's transitive closure,
       and H is reachable from W's entry point → select T)
    If T has direct import to worker source (Vitest pool pattern):
      Standard soll import graph — works natively
      |
      v
  Selected tests
```

### Test-to-worker binding

The fact collector extracts the worker entry point from the Miniflare constructor in the test file:

```typescript
// Pattern 1: scriptPath (pre-built output)
const mf = new Miniflare({
  scriptPath: "dist/index.js",    // ← extracted by MiniflareWorkerRef
  modules: true,
});

// Pattern 2: modules array
const mf = new Miniflare({
  modules: [
    { type: "ESModule", path: "dist/index.js" },  // ← extracted
  ],
});

// Pattern 3: Vitest pool direct import (no Miniflare constructor)
import worker from "../src/index";  // ← soll import graph handles natively
```

For patterns 1 and 2, the extracted path points to the **build output** (produced by `wrangler deploy --dry-run --outdir dist`). The sourcemap alongside it maps back to original source files.

### Wrangler build sourcemaps (validated by spike)

`wrangler deploy --dry-run --outdir dist` produces sourcemaps by default:
- `sources[]` contains relative paths to all original TypeScript files
- `sourcesContent` is embedded (self-contained map)
- `sourceRoot` is `"dist"` — paths resolve correctly via `path.resolve(sourceRoot, source)`
- App sources vs vendor (`node_modules/`) trivially filterable by path

### Selection granularity

| Level | Mechanism | When a source file changes... |
|---|---|---|
| **Per-worker** (default) | Sourcemap `sources[]` | All tests targeting that worker are selected |
| **Per-route** (with route plugins) | Route manifest + import graph transitive closure | Only tests targeting workers whose matched routes are affected |
| **Per-import** (Vitest pool direct import) | soll import graph | Standard affected-set — finest granularity, no build artifacts needed |

Per-worker granularity is the default and is sufficient for most Workers projects (typically small, single-purpose microservices). Per-route refinement is available when route plugins are configured for itty-router or Hono.

### `cloudflare:workers` virtual module resolver

The `@cloudflare/vitest-pool-workers` Vitest integration offers two test patterns:

| Pattern | Import | soll coverage |
|---|---|---|
| **Unit test** (direct import) | `import worker from "../src/index"` | Works natively — soll resolves full transitive closure |
| **Integration test** (virtual module) | `import { exports } from "cloudflare:workers"` | **Gap** — `cloudflare:workers` is a runtime protocol, resolves to `Unresolved` |

The `cloudflare:workers` specifier is injected at runtime by the Vitest pool's custom module resolver. It maps to whichever worker entry point is configured in `wrangler.toml` (the `main` field). Without a dedicated resolver, tests using this pattern are invisible to soll's affected set.

**Resolution**: A `WranglerConfig` specifier reducer that:
1. Detects imports of `cloudflare:workers` or `cloudflare:test`
2. Reads the wrangler config path from the Vitest config (`cloudflareTest({ wrangler: { configPath } })`)
3. Parses the `main` field from `wrangler.toml` / `wrangler.jsonc`
4. Rewrites `cloudflare:workers` → the worker entry point file
5. soll's import graph then resolves the transitive closure from there

This is structurally identical to existing config-based resolvers (`JestConfig`, `VitestConfig`) that read config files to resolve aliased specifiers.

### Diagnostics

| Code | Level | When |
|---|---|---|
| `MINIFLARE_DYNAMIC_PATH` | Warning | `scriptPath` or `modules[].path` is not a string literal — cannot resolve statically. All tests in the file selected conservatively when any file in the project changes. |
| `MINIFLARE_NO_SOURCEMAP` | Warning | Build output exists but no `.map` file alongside it. Cannot determine source file set. Conservative selection. |
| `MINIFLARE_STALE_BUILD` | Info | Build output is older than source files. Source set may be incomplete. Recommend rebuilding before test selection. |
| `WRANGLER_CONFIG_MISSING` | Warning | `cloudflare:workers` import detected but wrangler config path not found. Cannot resolve virtual module to entry point. |

### Multi-worker / service bindings

In a multi-worker setup, each worker has its own entry point, build output, and sourcemap. A test file may construct multiple Miniflare instances (one per worker) or use Miniflare's `workers` option for auxiliary workers.

For v1: each `MiniflareWorkerRef` in a test file is tracked independently. If a test constructs workers A and B, and a source file in worker B changes, the test is selected. Service binding call chains (worker A calls worker B internally) are not tracked — the test is only associated with the workers it directly constructs. This is conservative: changing worker B's source selects the test because the test constructs worker B.

### Configuration

```toml
# soll.toml — Cloudflare Workers projects
[workers]
# Build command to run before source set extraction.
# Soll runs this and parses the sourcemap from the output.
build = "npx wrangler deploy --dry-run --outdir dist"
outdir = "dist"

# Optional: wrangler config path for cloudflare:workers resolution
wrangler_config = "wrangler.toml"
```

When `[workers]` is absent, the `MiniflareWorkerRef` fact collector still runs (auto-detection from `new Miniflare(...)` calls), but the build step must be run manually before soll can extract the source set.

### Verification

| Scenario | Setup |
|---|---|
| Source file change (per-worker) | Change `src/lib/db.ts` → all tests targeting the worker selected |
| Route handler change (per-route, with route plugins) | Change `src/routes/orders.ts` → only tests targeting workers with `/api/orders` route selected |
| Test file change | Change `test/worker.test.ts` → always selected (test's own content changed) |
| New test file | Not in any mapping → always selected |
| Vitest pool direct import | Change `src/lib/db.ts` → `soll affected` includes test via import graph |
| `cloudflare:workers` pattern | Change `src/lib/db.ts` → test selected via WranglerConfig resolver rewriting `cloudflare:workers` → entry point |
| Dynamic scriptPath | `MINIFLARE_DYNAMIC_PATH` diagnostic → test selected conservatively |
| Missing sourcemap | `MINIFLARE_NO_SOURCEMAP` diagnostic → test selected conservatively |
| Multi-worker test | Test constructs workers A and B → source change in either worker selects the test |

## Layer 3: Hybrid Static + Dynamic Analysis

The adapter combines four information sources:

| Change type | Detection method | Rationale |
|---|---|---|
| Frontend source code (`src/**`) | Sourcemap manifest + network recording | No static import from test to app source |
| Backend source code (API routes, handlers) | Route manifest + HTTP request recording | No static import from test to backend code |
| Static assets (`public/`, `static/`) | Static asset manifest + asset request recording | No static import from test to static files |
| Test infrastructure (page objects, fixtures, helpers) | Static import graph (existing Soll) | Tests DO `import` these files |
| Test file itself changed | Always run | The test's behavior changed |
| New test file (not in mapping) | Always run | No mapping data exists |
| Playwright config changed | Configurable trigger (see config section) | Config affects all test behavior |
| Bundler config changed | Configurable trigger | Build output changes |

### Request classification

Every recorded in-scope request is classified using the three manifests:

| Classification | How identified | Mapping |
|---|---|---|
| Frontend asset (JS/CSS) | File extension + sourcemap presence | Sourcemap manifest → source files |
| Backend route (API or document) | Matches route manifest URL pattern | Handler file → soll import graph transitive closure |
| Static asset | Matches static-serving convention (`public/`, `static/`) | URL path → file in static directory |
| Unmapped | No match in any manifest | Diagnostic emitted (`ROUTE_UNMAPPED` / `STATIC_UNMAPPED`), test conservatively selected when files in the unmapped backend set change |

The **unmapped backend set** is precisely defined as: files referenced by `ROUTE_DYNAMIC` diagnostics (dynamic route registration), files in `ROUTE_PARTIAL` diagnostic scope (partially resolved plugins), and files in the route plugin entry-point's transitive import closure that are not covered by any resolved `RouteEntry`.

### Integration with existing NAPI bindings

```typescript
function selectTests(options: SelectOptions): SelectResult {
  const { gitRoot, changedFiles, allTests } = options;
  const store = MappingStore.load(gitRoot);
  const routeManifest = RouteManifest.load(gitRoot); // from soll route plugins

  // 1. Sourcemap manifest: changed file → tests that loaded chunks containing it
  const manifestAffected = store.getTestsForSourceFiles(changedFiles);

  // 2. Route manifest: changed handler file (or transitive dep) → tests that hit matching routes
  const scope = new Soll({ root: gitRoot });
  const routeAffected = store.getTestsForRouteHandlers(changedFiles, routeManifest, scope);

  // 3. Static assets: changed public/ file → tests that loaded that asset URL
  const staticAssetAffected = store.getTestsForStaticAssets(changedFiles, routeManifest);

  // 4. Static graph: test infrastructure (page objects, helpers) changes
  const staticAffected = new Set(
    scope.getAffectedFiles(changedFiles).affectedFiles.map(f => f.path)
  );

  // 5. Conservative fallback: tests with unmapped route hits
  //    "Unmapped backend files" are precisely defined as files referenced by
  //    route diagnostics: ROUTE_DYNAMIC (dynamic registration), ROUTE_PARTIAL
  //    (partially resolved routes), or files in route plugin entry-point
  //    transitive closure that aren't covered by any resolved RouteEntry.
  const unmappedBackendFiles = routeManifest.getUnmappedBackendFiles();
  const hasUnmappedBackendChange = changedFiles.some(f => unmappedBackendFiles.has(f));
  const testsWithUnmappedHits = store.getTestsWithUnmappedHits();

  // 6. Union + unconditional selections
  const selected = new Set<string>();
  const mappedTests = store.getAllMappedTests();

  for (const test of allTests) {
    const rel = toGitRelative(test, gitRoot);
    if (
      manifestAffected.has(rel) ||                              // frontend chunk affected
      routeAffected.has(rel) ||                                 // backend route handler affected
      staticAssetAffected.has(rel) ||                           // static asset affected
      staticAffected.has(rel) ||                                // test imports changed infrastructure
      (hasUnmappedBackendChange && testsWithUnmappedHits.has(rel)) || // conservative fallback
      !mappedTests.has(rel) ||                                  // new test, no mapping
      store.isTestContentChanged(rel)                           // test file itself was modified
    ) {
      selected.add(test);
    }
  }

  return {
    selectedTests: [...selected],
    skippedTests: allTests.filter(t => !selected.has(toGitRelative(t, gitRoot))),
    newTests: allTests.filter(t => !mappedTests.has(toGitRelative(t, gitRoot))),
  };
}
```

## Layer 4: Route Plugin Architecture (Backend Correlation)

Playwright tests interact with the backend via HTTP — no static import edge exists between a test and backend handler code. The route plugin system bridges this gap by statically extracting URL pattern → handler file mappings, then matching them against HTTP requests recorded during tests.

### Plugin model

Each framework provides a **fact collector** (per-file, parallelizable) and a **reducer** (cross-file, entry-point traversal). This mirrors soll's existing parser → graph pipeline.

#### Route fact collector (per-file)

Extracts raw route facts from individual files. No cross-file knowledge. Runs in parallel across all files.

```rust
/// Raw route fact extracted from a single file.
pub enum RouteFact {
    /// File registers a route handler.
    /// e.g., `app.get('/orders', getOrders)` or Next.js `app/api/orders/route.ts`
    Handler {
        pattern: String,
        methods: MethodSet,
        handler_ref: HandlerRef,  // inline, named function, or imported symbol
        span: Span,
    },
    /// File mounts a sub-router at a prefix.
    /// e.g., `app.use('/api', apiRouter)`
    Mount {
        prefix: String,
        router_ref: SymbolRef,   // the imported router variable
        span: Span,
    },
    /// File creates a router instance.
    /// e.g., `const router = express.Router()` or `new Hono()`
    RouterDefinition {
        variable: String,
        framework: FrameworkKind,
        span: Span,
    },
    /// File serves a static directory.
    /// e.g., `app.use(express.static('public'))`
    StaticMount {
        prefix: String,       // URL prefix, e.g., "/" or "/assets"
        directory: String,    // local directory, e.g., "public"
        span: Span,
    },
}

pub trait RouteFactCollector: Send + Sync {
    /// Extract route facts from a single file's AST.
    fn collect(&self, file: FileId, tree: &Tree, source: &[u8]) -> Vec<RouteFact>;

    /// Whether this collector should run on the given file.
    /// Filesystem plugins: match by path convention.
    /// Explicit plugins: match by presence of framework imports.
    fn applies_to(&self, file: FileId, facts: &FileFact) -> bool;
}
```

#### Route reducer (cross-file)

Consumes per-file route facts + the import graph, walks from the entry point, accumulates path prefixes through mount chains, and produces the final route manifest.

```rust
pub trait RouteReducer: Send + Sync {
    /// Given all per-file route facts and the import graph,
    /// assemble the complete route manifest.
    fn reduce(
        &self,
        entry_point: FileId,
        route_facts: &HashMap<FileId, Vec<RouteFact>>,
        graph: &ImportGraph,
    ) -> Result<RouteManifest, RouteReducerError>;
}
```

**Explicit-routing reducer** (Express, Fastify, Hono):
1. Starts at the entry point file
2. Finds `RouterDefinition` facts → identifies root router(s)
3. Follows `Mount` facts: resolves `router_ref` via import graph → finds the mounted file → recurses with accumulated prefix
4. Collects `Handler` facts along the way, prepending accumulated prefix
5. Resolves `StaticMount` facts into static directory mappings
6. Produces `RouteManifest` with fully-qualified URL patterns → handler files

**Filesystem-routing reducer** (Next.js, Remix, SvelteKit):
1. Scans the conventional directory (e.g., `app/` for Next.js)
2. Each file with a `Handler` fact gets its URL pattern derived from its filesystem path
3. No mount traversal needed — the filesystem IS the routing tree
4. **Composed files**: Walk the framework's composition tree to include layouts, error boundaries, templates, and root files that are NOT imported by route modules but ARE part of the rendering tree (Spike 3: Finding 4 — layouts are composed by the framework at runtime, not via import edges)
5. **Global files**: Flag middleware (`middleware.ts`), entry files (`instrumentation.ts`, `entry.server.tsx`), and config files as affecting all routes (Spike 3: these are NOT reachable from any route module)
6. Static directory is known by convention (e.g., `public/` for Next.js)

#### Plugin registration

```rust
pub trait RoutePlugin: Send + Sync {
    fn name(&self) -> &str;
    /// Auto-detection: inspects package.json deps or file conventions.
    /// Only called when soll.toml has no [routes] section.
    fn detect(&self, root: &Path, graph: &ImportGraph) -> bool;
    fn fact_collector(&self) -> &dyn RouteFactCollector;
    fn reducer(&self) -> &dyn RouteReducer;
}
```

#### Configuration

When `soll.toml` contains a `[routes]` section, only explicitly listed plugins are active. Auto-detection runs only when the section is absent.

```toml
# soll.toml — explicit configuration
[routes]
plugins = ["nextjs", "express"]

[routes.express]
entry = "src/server.ts"

# When [routes] is absent, auto-detection inspects package.json
# dependencies and file conventions to activate matching plugins.
```

Entry points for explicit-routing plugins can be configured in `soll.toml` or auto-detected from `package.json` `scripts.start` / `scripts.dev`.

### Route extraction depth (validated by Spike 4)

Route extraction handles two levels of complexity, with empirically validated extraction rates:

1. **Level 1: Simple direct routes** — `app.get('/orders', getOrders)` where the handler is a direct import or inline function. Statically extractable via tree-sitter. **Extraction rate: 100%** (25/25 across Express, Hono, itty-router — Spike 4)
2. **Level 2: Composed/mounted sub-routers** — `app.use('/api', apiRouter)` where sub-routers mount at prefixes. Resolved by following the router variable's import to the sub-router file and accumulating path prefixes through the mount chain. **Extraction rate: 97.3%** (36/37 — Spike 4). The single miss was itty-router `AutoRouter({ base: '/child' })` requiring multi-line constructor option parsing.
3. **Level 3: Dynamic route registration** — Routes generated in `forEach` loops, computed from config objects, or registered via middleware factories. **Not statically analyzable** (0/53 — Spike 4). These trigger a `ROUTE_DYNAMIC` diagnostic and the affected routes use conservative fallback.

**Key insight from Spike 4**: For soll's use case (test selection), **file-level extraction** matters more than full path composition. At the file level, extraction is **100% across all 9 projects** — even Level 3 "failures" correctly identify which files contain route handlers. The `ROUTE_DYNAMIC` diagnostic fires but the handler file is still linked to the route.

### Crate structure

```
crates/
  routes/                # shared types, traits, RouteManifest, URL pattern matching
  routes-nextjs/         # fact collector: filesystem conventions (app/, pages/api/)
                         # reducer: path-from-filesystem, static dir: public/
  routes-remix/          # fact collector: app/routes/ conventions
                         # reducer: flat-file + dot-delimited routing, static dir: public/
  routes-sveltekit/      # fact collector: src/routes/ +server.ts conventions
                         # reducer: directory-based routing, static dir: static/
  routes-express/        # fact collector: tree-sitter extraction of .get/.post/.use/.static
                         # reducer: entry-point traversal, prefix accumulation
  routes-hono/           # fact collector: tree-sitter extraction of .get/.post/.use/.route
                         # reducer: entry-point traversal, prefix accumulation
  routes-itty-router/    # fact collector: tree-sitter extraction of .get/.post/.all/.handle
                         # reducer: entry-point traversal, flat route accumulation
```

**Dependencies:** `crates/routes/` depends on `core`. Each framework crate depends on `routes` and `parser` (for tree-sitter access in explicit-routing crates). The graph crate consumes route manifests but does not depend on any framework crate — the plugin registry is injected at runtime.

### Framework-specific conventions

#### Filesystem-routed frameworks

Route plugins cover **all HTTP-handled routes**: document/page routes, API routes, server loaders/actions, and route-bound layouts.

| Framework | Route directory | Document routes | API routes | Server data loading | Composed files (Spike 3) | Global files (Spike 3) | Static directory |
|---|---|---|---|---|---|---|---|
| Next.js App Router | `app/` | `page.tsx` → URL from directory | `route.ts` → URL from directory | Server Components, `generateMetadata`, `generateStaticParams` | `layout.tsx`, `loading.tsx`, `error.tsx`, `template.tsx` at each segment level (walk up directory tree from page) | `middleware.ts`, `instrumentation.ts`, `next.config.ts` | `public/` |
| Next.js Pages | `pages/` | `pages/**/*.tsx` → URL from path | `pages/api/**/*.ts` → URL from path | `getServerSideProps`, `getStaticProps` | `pages/_app.tsx`, `pages/_document.tsx` | `middleware.ts`, `next.config.ts` | `public/` |
| Remix | `app/routes/` | Route modules with `default` export | Route modules with `action` export | `loader`, `action` exports in route modules | `app/root.tsx` (always ancestor of all routes) | `app/entry.server.tsx`, `app/entry.client.tsx` | `public/` |
| SvelteKit | `src/routes/` | `+page.svelte` + `+page.server.ts` | `+server.ts` → URL from directory | `+page.server.ts` `load` function, `+layout.server.ts` | `+layout.svelte`, `+layout.server.ts` at each segment level | `hooks.server.ts`, `hooks.client.ts` | `static/` |

#### Explicit-routed frameworks

| Framework | Root detection | Route patterns | Static serving |
|---|---|---|---|
| Express | `express()` call | `.get()`, `.post()`, `.use()`, `.all()`, `.route()` | `express.static(dir)` |
| Fastify | `fastify()` or `Fastify()` call | `.get()`, `.post()`, `.register()`, `.route()` | `@fastify/static` config |
| Hono | `new Hono()` call | `.get()`, `.post()`, `.use()`, `.route()`, `.basePath()` | `serveStatic()` middleware |
| itty-router | `Router()` or `AutoRouter()` call | `.get()`, `.post()`, `.all()`, `.handle()` | N/A (typically paired with Cloudflare Workers static assets or external CDN) |

### Route manifest output

```rust
/// The assembled route manifest for a project.
pub struct RouteManifest {
    /// All resolved routes: URL pattern → handler file.
    pub routes: Vec<RouteEntry>,
    /// Static directory mappings: URL prefix → local directory.
    pub static_dirs: Vec<StaticDirEntry>,
    /// Files that affect all routes but aren't imported by any route module.
    /// Includes middleware, entry files, framework config. (Spike 3: Finding 4)
    pub global_files: Vec<FileId>,
    /// Diagnostics from route extraction.
    pub diagnostics: Vec<RouteDiagnostic>,
}

pub struct RouteEntry {
    /// URL pattern (e.g., "/api/orders/:id").
    pub pattern: RoutePattern,
    /// Git-root-relative path to the handler file.
    pub handler_file: FileId,
    /// Framework-composed files that affect this route but are NOT imported by
    /// the handler file (e.g., layouts, error boundaries). (Spike 3: Finding 4)
    /// soll's import graph is run on each of these files for transitive closure.
    pub composed_files: Vec<FileId>,
    /// HTTP methods this route handles, or ALL.
    pub methods: MethodSet,
    /// Exact (filesystem routing) or Heuristic (explicit routing).
    pub confidence: RouteConfidence,
}

pub struct StaticDirEntry {
    /// URL prefix where static files are served (e.g., "/").
    pub url_prefix: String,
    /// Git-root-relative path to the static directory (e.g., "public").
    pub directory: String,
}
```

## Layer 5: Static Asset Mapping

Static assets served from conventional directories (`public/`, `static/`) are mapped by URL path to files on disk.

### Mapping algorithm

```
For each recorded in-scope asset request (images, fonts, SVGs, etc.):
  1. Strip the origin to get the URL path: /images/logo.png
  2. For each StaticDirEntry in the route manifest:
     a. If URL path starts with entry.url_prefix:
        Strip prefix, prepend entry.directory
        e.g., /images/logo.png → public/images/logo.png
     b. Verify file exists at the resolved path
     c. If found: record test → static file dependency
  3. If no StaticDirEntry matches:
     Emit STATIC_UNMAPPED diagnostic
     Test is conservatively selected when any unmapped file changes
```

### Imported vs served assets

| Asset type | How tracked | Example |
|---|---|---|
| Imported assets (`import logo from './logo.svg'`) | Already in soll's import graph via static import edges | `Component.tsx` → `logo.svg` |
| Bundler-processed assets | Sourcemap (if emitted for asset types) or import graph | Webpack asset modules |
| Static/public assets (served by convention) | Static asset manifest via URL→file mapping | `public/images/logo.png` served as `/images/logo.png` |

### SSR / server-side data loading (validated by Spike 3)

Client sourcemaps alone are **insufficient** for server-only route logic. Spike 3 empirically confirmed this:

- **Next.js App Router**: ZERO app source files appear in any of the 9 client sourcemap files. Not `page.tsx`, not `lib/db.ts`, not even shared utilities like `lib/cart.ts` — because their only consumer is a Server Component which delivers RSC payload (not JavaScript) to the browser.
- **Remix**: Route module files (e.g., `orders.tsx`) appear in client sourcemaps, but ONLY the React component (default export) is bundled. The `loader` function and all `.server.ts` imports are completely tree-shaken from client bundles.

Route plugins address this by mapping **document routes** (not just API routes) to their route module files. When a test navigates to `GET /checkout`, the route manifest maps it to `app/checkout/page.tsx`. Soll's import graph then computes the transitive closure from that file, covering:

- Server Component code (Spike 3: `soll inspect app/checkout/page.tsx` → `lib/db.ts` → `lib/connection.ts`)
- Data-loading functions (Spike 3: Remix `loader` → `db.server.ts` → `connection.server.ts`)
- Server-only utility imports (DB clients, auth checks)
- Layout files must be added via **composed files** (Spike 3: layouts are NOT in the import graph — they are composed by the framework)

This is why route plugins must cover **all HTTP-handled routes** (document + API), not just API endpoints. Without document route coverage, changes to server-only code would be invisible to the selection engine.

## Diagnostics (Route & Static Asset)

All diagnostics go through soll's existing source-located diagnostic system.

| Code | Level | When |
|---|---|---|
| `ROUTE_UNMAPPED` | Warning | In-scope HTTP request URL matches no route manifest entry. Test conservatively selected when any file in the unmapped backend set changes. |
| `ROUTE_DYNAMIC` | Info | Route registration uses non-literal pattern (e.g., computed string, loop). Conservative fallback applied for that route. |
| `ROUTE_PLUGIN_MISSING` | Warning | Framework detected in `package.json` dependencies but no route plugin is active (neither auto-detected nor configured). Backend API calls won't be mapped to handler files. |
| `ROUTE_PARTIAL` | Info | Plugin resolved N/M routes statically. Remainder uses conservative fallback. |
| `ROUTE_ENTRY_MISSING` | Error | Explicit-routing plugin configured in `soll.toml` but the specified entry point file was not found. |
| `STATIC_UNMAPPED` | Warning | In-scope asset request URL matches no static directory in the route manifest. Test conservatively selected when any file in the unmapped backend set changes. |

## Reporter Design: Always-On Hybrid

A single Playwright reporter that ALWAYS does both jobs on every run:
1. **Select**: skip unaffected tests based on existing mapping
2. **Record**: collect network traffic from tests that DO run, update the mapping

This means the mapping is continuously refreshed. No separate "training" step. No staleness concerns.

```typescript
import type { Reporter, FullConfig, Suite, TestCase, TestResult } from "@playwright/test/reporter";

export default class SollReporter implements Reporter {
  private store: MappingStore;
  private selector: TestSelector;
  private gitRoot: string;
  private changedFiles: string[];

  onBegin(config: FullConfig, suite: Suite): void {
    // 1. Resolve git root via @soll/native
    // 2. Auto-detect changed files from git (vs base branch)
    // 3. Load existing mapping from .soll/playwright/
    // 4. Load route manifest via soll route plugins (NAPI)
    // 5. Resolve in-scope origins from Playwright config + reporter config
    // 6. Compute selection (which tests to skip)
    // 7. Store selection decision for use in onTestBegin
  }

  onTestBegin(test: TestCase, result: TestResult): void {
    // If test is not in selected set: call test.skip()
    // Otherwise: test runs normally, network recording active
  }

  onTestEnd(test: TestCase, result: TestResult): void {
    // Collect recorded network URLs from this test's attachments
    // Classify each URL: frontend asset / backend API / static asset / unmapped
    // Frontend assets: resolve sourcemaps → source files
    // Backend API calls: match against route manifest → handler files
    // Static assets: match against static dir mappings → asset files
    // Unmapped URLs: emit ROUTE_UNMAPPED / STATIC_UNMAPPED diagnostic
    // Update mapping entry for this test (append/merge)
  }

  async onEnd(): Promise<void> {
    // Prune entries for deleted tests
    // Apply content-hash invalidation
    // Flush updated mapping to disk
  }
}
```

### Cold start behavior

On the very first run (no mapping file exists):
- All tests are selected (nothing to skip)
- Network traffic is recorded for every test
- Sourcemaps are parsed, mapping is built from scratch
- Second run onwards can skip unaffected tests

### Fixture injection (validated by Spike 1)

The integration uses three cooperating components:

1. **`globalSetup`** — Calls `@soll/native` napi to compute the affected set from git, writes selection to `.soll/playwright/selection.json`, sets `process.env.SOLL_SELECTION_PATH`. (Spike 1: SPIKE-005)

2. **Auto-fixture** (`test.extend`) — Users import `{ test }` from `@soll/playwright` instead of `@playwright/test`. The fixture:
   - Reads the selection file and calls `testInfo.skip('soll: not affected')` for unaffected tests
   - Instruments each page with `page.on('response')` to record URLs
   - Attaches recorded URLs as JSON via `testInfo.attach('_soll-recording', ...)` on test end
   - Falls back to running all tests if selection file is missing (cold start / CI without cache)
   (Spike 1: SPIKE-004, SPIKE-008, SPIKE-009)

3. **Reporter** — Reads `result.attachments` in `onTestEnd`, classifies URLs against manifests, updates the mapping store. (Spike 1: SPIKE-009)

**Constraint**: Playwright reporters cannot skip tests or inject fixtures (Spike 1: SPIKE-002). The auto-fixture approach requires one import change per test file. This is a one-time mechanical change, automatable via codemod. A CLI file-filter approach (zero changes) is available as a fallback (Spike 1: SPIKE-003).

## Storage: Append-Only Mapping

### Location

`.soll/playwright/mapping.json` — machine-agnostic (all paths are git-root-relative).

This directory should be cached across CI runs (GitHub Actions cache, etc.) and can be shared between team members.

### Format

```typescript
interface MappingFile {
  /** Schema version for forward compatibility. */
  schemaVersion: 1;
  /**
   * Per-test mapping entries. Append-only: new runs add/update entries.
   * Keyed by composite key: `${testPath}::${projectName}`.
   * Different Playwright projects (Chromium/Firefox, different baseURLs,
   * feature flags) may load different chunks and hit different routes.
   */
  tests: Record<string, TestMappingEntry>;
}

interface TestMappingEntry {
  /** Content hash of the test file when this entry was last updated. */
  testContentHash: string;
  /** Timestamp (ISO-8601) of last update. */
  updatedAt: string;
  /** Git revision when last updated. */
  updatedAtRevision: string;
  /** Source files this test depends on, derived from loaded chunks + sourcemaps. */
  sourceFiles: SourceFileEntry[];
  /** Backend handler files this test depends on, derived from HTTP requests + route manifest. */
  routeHandlerFiles: SourceFileEntry[];
  /** Static asset files this test depends on, derived from asset requests + static dir mapping. */
  staticAssetFiles: SourceFileEntry[];
  /** Origin-stripped script paths loaded during the test (for debugging / re-resolution). */
  loadedScripts: string[];
  /** Origin-stripped HTTP requests recorded during the test (for debugging / re-resolution). */
  apiRequests: ApiRequestEntry[];
  /** Whether all loaded scripts had resolvable sourcemaps. */
  fullyResolved: boolean;
  /** Whether all HTTP requests were mapped to route handlers. */
  routesFullyResolved: boolean;
  /** Whether all asset requests were mapped to static files. */
  assetsFullyResolved: boolean;
}

interface ApiRequestEntry {
  /** HTTP method. */
  method: string;
  /** URL path (origin-stripped). */
  path: string;
  /** Route manifest entry that matched, if any. */
  matchedRoute?: string;
}

interface SourceFileEntry {
  /** Git-root-relative path. */
  path: string;
  /** Content hash of the source file when this entry was last updated. */
  contentHash: string;
}
```

### Append-only semantics

- **New test**: entry added on first run
- **Existing test re-run**: entry updated (sourceFiles replaced with latest recording)
- **Skipped test**: entry left untouched
- **Deleted test**: entry pruned in `onEnd()`

### Project-aware mapping and clobbering prevention

Different Playwright projects (e.g., Chromium vs Firefox, desktop vs mobile, different `baseURL`) may load different chunks and hit different routes. The mapping key is a composite of test path and project name:

```
key = `${gitRelativeTestPath}::${projectName}`
```

This prevents clobbering: running `e2e/checkout.spec.ts` under the "chromium" project won't overwrite the mapping recorded under the "firefox" project. Each project's mapping evolves independently.

When the selector computes affected tests, it unions across all projects for a given test path — if any project's mapping says the test is affected, the test is selected.

### Sharding support

When Playwright runs sharded across N machines, each shard writes its own mapping updates. The store supports this via:

1. Each shard writes to a shard-specific file: `.soll/playwright/mapping-shard-{N}.json`
2. On read, the selector loads ALL shard files and unions entries per test key (`testPath::projectName`)
3. If the same test key appears in multiple shards (e.g., re-run across shards), take the most recently updated entry
4. An optional merge step combines shard files into a single `mapping.json` after all shards complete

### Pruning strategy (v1)

Simple replace-on-run, prune-on-delete:

- **Test runs**: entry is replaced with fresh recording data (sourceFiles, routeHandlerFiles, staticAssetFiles, apiRequests all overwritten)
- **Test skipped**: entry left untouched
- **Test deleted**: entry removed in `onEnd()` when test is absent from suite
- **Source file renamed/moved**: old path in entry won't match changed files. Mapping self-heals on next run when the test re-runs and records the new paths

Content hashes on `SourceFileEntry` are retained for debugging and freshness visibility (e.g., "this mapping was recorded when `cart.ts` had hash X") but are **not** used for eviction decisions in v1. This avoids the complexity and cost of hashing all source files on every selection pass.

## Edge Cases & Mitigations

### Coverage completeness

| Edge case | Impact | Mitigation |
|---|---|---|
| New tests (not in mapping) | No data | Always run. First run builds their mapping entry. |
| Deleted tests | Stale entries | Pruned in `onEnd()` when test is absent from suite. |
| Source file renamed/moved | Old path no longer in current files | Entry remains but old path won't match changed files. New path has no entry. Test runs if it loads a chunk containing the new path. Mapping self-heals on next run. |
| Dynamic `import()` / code splitting | Only executed paths recorded | Correct: if the chunk wasn't loaded, the test doesn't exercise that code. Non-loaded code changes don't affect the test. |
| Conditional chunk loading (deferred, lazy) | Chunk may not be loaded in every run | Union across runs: if a chunk was EVER loaded by a test, it stays in the mapping. Combined with append-only store, coverage grows monotonically. |
| Non-deterministic lazy loading | Different chunks loaded on different runs | Union semantics handle this. Mapping converges over multiple runs. |
| File never covered by any test | No entry | Zero tests selected for changes to that file. This is correct: if no test exercises the code, no test will fail. |

### Bundler concerns

| Edge case | Mitigation |
|---|---|
| Vite dev mode (unbundled ESM) | URL heuristic works: `http://localhost:3000/src/App.tsx` → `src/App.tsx`. Sourcemaps optional but improve reliability. |
| Production/preview builds (bundled) | Full sourcemap resolution. `sources[]` array in .map file is authoritative. |
| Tree-shaking | Bundler removes unused exports from chunks. Sourcemap accurately reflects what's IN the chunk. If tree-shaking removes code, it's not in sources[] → not in mapping. Correct behavior. |
| CSS modules / Tailwind / PostCSS | **Dev mode**: CSS served as JS modules with inline sourcemaps; URL path maps directly to source file (`/src/styles.scss` → `src/styles.scss`). **Production**: Vite does NOT produce CSS sourcemaps (`build.sourcemap: true` only generates `.js.map`). CSS tracking in production relies on JS import graph (soll already tracks `import './styles.css'` statically). Transitive CSS deps (`@import`, `@use`) appear only in dev sourcemaps, not as separate HTTP requests. (Spike 7) |
| Static assets (images, fonts, SVG) | Tracked via widened `page.route('**/*')` interception. Asset URLs mapped to files in static directories (public/, static/) via route manifest's `StaticDirEntry`. Unmapped asset URLs emit `STATIC_UNMAPPED` diagnostic. |
| HMR artifacts in dev mode | Filter via `hmrPatterns` config. Spike 8 documented complete URL sets: Vite serves 8 infrastructure URLs (3 prefix patterns: `/@vite/`, `/@react-refresh`, `/node_modules/`), Next.js serves all code under `/_next/`. 7 glob patterns cover both bundlers with zero false positives/negatives. |
| Sourcemaps disabled | URL heuristic fallback. If that fails, test marked "unresolvable" for affected chunks. Diagnostic emitted recommending sourcemaps. |
| Chunk hashing changes between builds | Chunk URL changes but sourcemap content is the same. URL-to-manifest mapping re-resolved on each run. No issue. |
| Inline scripts (no separate URL) | Invisible to `page.route()`. Contents not tracked. v1 limitation — most apps use external scripts. |

### Browser complexity

| Edge case | Mitigation |
|---|---|
| Firefox / WebKit | `page.route()` works in all browsers. Full cross-browser support. |
| Multiple pages per test | `context.on('page')` instruments each page. All URLs unioned per test. |
| Cross-origin iframes | Separate page context. Best-effort instrumentation. v1 limitation. |
| Popup windows | Caught by `context.on('page')`. Instrumented automatically. |
| Web Workers importing scripts | Worker script URL recorded if fetched via page. `importScripts()` within workers NOT intercepted. v1 limitation. |
| Service Workers | Out of scope v1. |

### Route extraction edge cases

| Edge case | Impact | Mitigation |
|---|---|---|
| Dynamic route registration (loops, config-driven) | Routes not statically extractable | `ROUTE_DYNAMIC` diagnostic. Tests hitting those endpoints use conservative fallback. |
| Parameterized routes (`/orders/:id`) | URL must match pattern, not exact path | Route manifest uses pattern matching: `/api/orders/123` matches `/api/orders/:id`. |
| Catch-all / wildcard routes (`/api/*`, `[...slug]`) | Broad match | Correctly modeled as wildcard patterns in the route manifest. |
| Multiple frameworks in same repo | Overlapping route spaces | Multiple plugins can be active simultaneously. Each contributes to the same RouteManifest. |
| Route handler shared across routes | One file handles multiple patterns | Multiple RouteEntry values point to the same handler file. Change to file affects all matching tests. |
| Middleware-only files (no route handlers) | Not a route, but affects request handling | Middleware files are transitive dependencies of handler files via the import graph. Covered by soll's transitive closure. |
| Route file renamed/moved | Old pattern → old file no longer exists | Route manifest rebuilt on each run from current source. Self-heals. |
| Express `express.static()` with virtual prefix | `app.use('/assets', express.static('public'))` | Extracted as `StaticMount { prefix: "/assets", directory: "public" }`. |

### False negatives (the critical concern)

The sourcemap manifest approach is **complete for bundled code when sourcemaps are present and correct**: if a source file is in a chunk's sourcemap, and a test loads that chunk, the mapping exists. False negatives can only arise from:

| False negative source | Likelihood | Mitigation |
|---|---|---|
| Server-side code changes (API routes, handlers) | Low | Route plugin architecture maps HTTP requests → handler files → soll import graph transitive closure. Conservative fallback for unmapped routes. Spike 3 confirmed soll resolves full transitive deps from route modules. |
| Server-side code with dynamic route registration | Medium | Routes registered in loops or from config objects cannot be statically extracted. `ROUTE_DYNAMIC` diagnostic emitted. Tests hitting those routes use conservative fallback. Spike 4: 0/53 dynamic routes extracted (expected), but handler files still identified at file level (100%). |
| SSR / data-loading code (Server Components, loaders) | Low | Route manifest maps document URL → route module → soll import graph transitive closure. Spike 3 confirmed: Next.js Server Components have ZERO presence in client sourcemaps; Remix loaders completely tree-shaken from client bundles. Route plugins are the only path to cover this code. |
| Framework-composed files (layouts, root files) | Low | Route plugins add `composed_files` by walking the framework's composition tree. Spike 3 confirmed: layouts are NOT imported by route modules — they must be discovered via directory walking (Next.js) or convention (Remix root.tsx). |
| Global files (middleware, entry points) | Low | Route manifest `global_files` list. Changes to these files trigger conservative selection for all tests that hit any route. Spike 3 confirmed: middleware.ts, instrumentation.ts, entry.server.tsx are unreachable from route modules. |
| Static asset changes (images, fonts, SVGs) | Low | Static asset manifest maps asset URLs → files in public/static directories. `STATIC_UNMAPPED` diagnostic for unresolvable asset URLs. |
| Inline scripts (embedded in HTML) | Low | Rare in modern apps. Inline scripts should be moved to external files. |
| Dynamic script injection (`document.createElement('script')`) | Low | URL appears in network traffic if fetched. Only missed if constructed from data URL or blob. |
| Third-party script changes | N/A | Filtered out — cross-origin requests are not recorded. |
| Environment variable changes affecting runtime behavior | Low | `configTriggers` includes `.env*` files. |
| Database schema/seed data changes | Low | Not a source file concern. Out of scope. |

**The productive limitation**: sourcemaps must be enabled. With correct sourcemaps, the chunk→source mapping is complete and deterministic. Without sourcemaps, the system gracefully degrades to URL-based heuristics but is not guaranteed complete. Sourcemap correctness depends on the bundler and its plugins — misconfigured builds can produce incomplete or incorrect maps.

## Configuration

```typescript
interface SollPlaywrightConfig {
  /**
   * Glob patterns for tests that always run regardless of mapping.
   * Use for visual regression tests, smoke tests, or tests depending on assets.
   * @default []
   * @example ["**/visual-*.spec.ts", "**/smoke-*.spec.ts"]
   */
  alwaysRun?: string[];

  /**
   * File patterns that trigger ALL tests to run when changed.
   * Intended for files that affect all test behavior.
   * @default ["playwright.config.*", ".env*"]
   */
  runAllTriggers?: string[];

  /**
   * Base branch for git diff (auto-detected if omitted).
   * @default auto-detect (main or master)
   */
  baseBranch?: string;

  /**
   * Directory for mapping storage, relative to git root.
   * @default ".soll/playwright"
   */
  storageDir?: string;

  /**
   * Additional origins to consider in-scope for recording.
   * localhost/127.0.0.1/[::1] are always in-scope.
   * Origins from Playwright baseURL and webServer config are auto-included.
   * Use this for non-localhost services (Docker containers, custom hostnames).
   * @default []
   * @example ["http://api.local:4000", "http://backend:8080"]
   */
  inScopeOrigins?: string[];

  /**
   * URL patterns to exclude from recording (e.g., analytics, third-party).
   * @default ["**/node_modules/**"]
   */
  excludeUrlPatterns?: string[];

  /**
   * URL patterns matching HMR/dev-server infrastructure to ignore. (Spike 8)
   * @default ["/@vite/**", "/@react-refresh", "/@id/**", "/node_modules/**",
   *           "/_next/**", "/__nextjs/**", "/**\/*hot-update*", "/favicon.ico"]
   */
  hmrPatterns?: string[];
}
```

### User-facing setup

```typescript
// playwright.config.ts — add reporter + globalSetup
import { defineConfig } from "@playwright/test";

export default defineConfig({
  reporter: [
    ["html"],
    ["@soll/playwright/reporter", {
      // All optional, sensible defaults
      alwaysRun: ["**/visual-*.spec.ts"],
    }],
  ],
  globalSetup: "@soll/playwright/setup",
});
```

```typescript
// Each test file — one import change (automatable via codemod)
import { test, expect } from "@soll/playwright";
```

**No bundler plugins. No CLI commands. No additional build steps.**

## API Surface

### Package exports

```typescript
// @soll/playwright

/** Always-on Playwright reporter: records network traffic + selects tests. */
export { default as SollReporter } from "./reporter";

/** Programmatic test selection (for advanced CI integration). */
export { selectTests, type SelectOptions, type SelectResult } from "./selector";

/** Mapping store access (for tooling / debugging). */
export { MappingStore, type MappingFile, type TestMappingEntry } from "./mapping-store";

/** Sourcemap resolution (for tooling / debugging). */
export { SourcemapResolver } from "./sourcemap-resolver";

/** Request classification (for tooling / debugging). */
export { RequestClassifier } from "./request-classifier";
```

### package.json

```json
{
  "name": "@soll/playwright",
  "version": "0.1.0",
  "main": "dist/index.js",
  "types": "dist/index.d.ts",
  "exports": {
    ".": "./dist/index.js",
    "./reporter": "./dist/reporter.js"
  },
  "dependencies": {
    "@soll/native": "workspace:*",
    "@jridgewell/trace-mapping": "^0.3.0"
  },
  "peerDependencies": {
    "@playwright/test": ">=1.40.0"
  }
}
```

## Verification

### Unit tests (TypeScript — Playwright adapter)

| Module | What to verify |
|---|---|
| `sourcemap-resolver` | Inline sourcemaps, external .map, chained maps, sourceRoot normalization, protocol stripping, git-relative conversion, missing sourcemaps, URL heuristic fallback |
| `mapping-store` | Write/read roundtrip, append semantics, shard file merging, content-hash pruning, deleted test cleanup, route handler + static asset entries |
| `selector` | Frontend + backend + static asset union, new test inclusion, always-run patterns, config triggers, test-content-change detection, conservative fallback for unmapped routes |
| `network-collector` | URL recording, response body capture, deduplication, multi-page aggregation, cross-origin filtering |
| `request-classifier` | Frontend asset / backend API / static asset / unmapped classification against manifests |
| `path-utils` | URL→chunk path, git-relative normalization, protocol stripping |

### Unit tests (Rust — route plugins)

| Crate | What to verify |
|---|---|
| `routes` | URL pattern matching (exact, parameterized, wildcard), RouteManifest construction, StaticDirEntry matching |
| `routes-nextjs` | App Router `route.ts` conventions, Pages API `pages/api/` conventions, dynamic segments `[id]`, catch-all `[...slug]`, route groups `(group)`, public/ static dir |
| `routes-remix` | Dot-delimited flat files, nested directory routes, dynamic segments `$id`, splat routes `$`, public/ static dir |
| `routes-sveltekit` | `+server.ts` conventions, dynamic parameters `[id]`, optional parameters `[[id]]`, static/ dir |
| `routes-express` | `.get()/.post()/.use()/.all()/.route()` extraction, `express.Router()` detection, `express.static()` extraction, sub-router mount prefix accumulation, entry-point traversal |
| `routes-hono` | `.get()/.post()/.use()/.route()/.basePath()` extraction, `new Hono()` detection, `serveStatic()` extraction, sub-app mounting, entry-point traversal |
| `routes-itty-router` | `.get()/.post()/.all()/.handle()` extraction, `Router()`/`AutoRouter()` detection, nested router composition via `.all('*', childRouter.handle)`, entry-point traversal |

### Integration tests

| Scenario | Setup |
|---|---|
| Cold start → warm run | Scaffold Vite+React app with Playwright tests. First run builds mapping. Second run (with source change) selects correctly. |
| Vite dev mode (unbundled) | Verify URL heuristic works for unbundled ESM serving. |
| Vite production build | Verify full sourcemap resolution with bundled chunks. |
| CSS change tracking | Modify a .css/.scss file, verify test that loaded the CSS chunk is selected. |
| Sharded execution | Run with `--shard=1/2` and `--shard=2/2`, verify shard files merge correctly. |
| Page object change | Modify a page object file, verify static graph catches the dependent test. |
| New test added | Add test file, verify it's selected (not in mapping). |
| Test retry union | Test that fails and retries should union URLs from all attempts. |
| Document route change (server component) | Next.js `app/checkout/page.tsx` Server Component changed → test that navigates to `/checkout` selected via route manifest, even though server-only code doesn't appear in client sourcemaps. |
| Document route transitive dep change | Remix loader imports `src/lib/db.ts` which changed → test that navigates to loader's route selected via route manifest + import graph transitive closure. |
| Backend API change (filesystem routing) | Next.js `app/api/orders/route.ts` changed → test that hits `GET /api/orders` selected. |
| Backend API change (explicit routing) | Express handler file changed → test that hits matching route selected. |
| Backend transitive dep change | DB utility imported by handler changed → test that hits the handler's route selected via import graph transitive closure. |
| Static asset change | Modify `public/images/logo.png` → test that loaded `/images/logo.png` selected. |
| Unmapped route conservative fallback | Test hits URL not in route manifest → test selected when any unmapped backend file changes. Diagnostic emitted. |
| Sub-router mount chain | Express app mounts `/api` → apiRouter mounts `/orders` → handler at full path `/api/orders` correctly resolved. |
| Route plugin auto-detection | Project with Next.js in dependencies → nextjs plugin auto-activated when no soll.toml `[routes]` section. |
| Route plugin explicit config | `soll.toml` `[routes]` section → only listed plugins active, auto-detection skipped. |
| In-scope origin filtering | Frontend on :3000, backend API on :4000 (both localhost) → both recorded. External OAuth provider → not recorded. |
| Multi-origin backend | Test hits `http://localhost:3000` (frontend) and `http://localhost:4000/api/orders` (backend) → both mapped correctly via in-scope origins. |

### Completed Spikes

All foundational spikes are complete. Findings have been incorporated into the brief above.

| Spike | Status | Finding location | Key result |
|---|---|---|---|
| 1. Playwright Integration | **Done** | `spikes/playwright-integration/spike-1-findings.md` | globalSetup + auto-fixture + reporter. One import change per test file. Cross-browser, sharding, retries all validated. |
| 2. Recording Primitive | **Done** | `spikes/playwright-integration/spike-2-findings.md` | Resolved by Spike 1: `page.on('response')` URL-only, no body access needed, filesystem sourcemap resolution. |
| 3. Server-Side Route Coverage | **Done** | `spikes/server-side-routes/spike-3-findings.md` | Client sourcemaps miss ALL server code. Route manifest + soll import graph covers full transitive closure. Layouts need framework-specific directory walking. |
| 4. Route Extraction Accuracy | **Done** | `spikes/route-extraction/spike-4-findings.md` | Level 1: 100%, Level 2: 97.3%, Level 3: 0% (expected). File-level extraction: 100%. tree-sitter on call expressions sufficient. |
| 5. Diagnostics Channel Recording | **Done** | `spikes/diagnostics-channel/spike-5-findings.md` | Dual channel subscription confirmed. Per-worker isolation confirmed. Bun fetch wrapper works. Single setupFile, zero test changes. |

### Follow-up Spikes

All follow-up spikes are complete. Findings integrated into the brief above.

| Spike | Status | Finding location | Key result |
|---|---|---|---|
| 6. Jest Worker Identification | **Done** | `spikes/jest-worker/spike-6-findings.md` | `expect.getState().testPath` via `setupFilesAfterEnv`. Per-worker isolation confirmed even for same-worker sequential execution. |
| 7. CSS Sourcemap Resolution | **Done** | `spikes/css-sourcemaps/spike-7-findings.md` | Dev mode: CSS sourcemaps use absolute paths, same algorithm works. Production: Vite does NOT produce CSS sourcemaps. CSS tracking relies on JS import graph. |
| 8. HMR URL Filtering | **Done** | `spikes/hmr-filtering/spike-8-findings.md` | 7 glob patterns cover Vite + Next.js with zero false positives/negatives. |
| 9. Dynamic Import Handling | **Done** | `spikes/dynamic-imports/spike-9-findings.md` | ReactLazyCollector exists but edges not applied in `inspect` path — integration bug filed as #48. Low impact for brief. |
| 10. Wrangler Build Sourcemaps | **Done** | `spikes/miniflare/spike-miniflare-findings.md` | Sourcemaps produced by default. `sources[]` has all TS files. Self-contained with `sourcesContent`. |
| 11. dispatchFetch Interception | **Done** | `spikes/miniflare/spike-miniflare-findings.md` | Instance wrapper works (prototype patch fails). Not needed for static-only design but validates runtime fallback. |
| 12. Vitest Pool Import Graph | **Done** | `spikes/vitest-pool-workers/spike-vitest-pool-findings.md` | Direct import works natively in soll. `cloudflare:workers` virtual module is opaque — needs WranglerConfig resolver. |

## Out of Scope (v1)

| Feature | Rationale | Future |
|---|---|---|
| V8 coverage refinement (narrow within chunks) | Manifest-only is correct, just coarser | v2 |
| Node.js V8 server-side profiling | Route plugin architecture provides static coverage without instrumentation | v2 |
| Service Worker tracking | Limited API | v2 |
| Cross-origin iframe tracking | Security restrictions | v2 |
| Inline script tracking | Rare in modern apps | v2 |
| Web Worker `importScripts()` tracking | Not interceptable via page.route | v2 |
| Automatic sourcemap verification | Validate that sourcemaps are present/correct | v2 |
| Remote/shared mapping cache | Requires network infrastructure | v2+ |
| Non-Node.js backend stacks (Rust, Kotlin, PHP) | Route plugin architecture is extensible but v1 targets Node.js only | v2 |
| Decorator-based routing (NestJS) | Requires understanding TS decorators as route metadata | v2 |

## File Manifest

### Rust crates (route plugin architecture)

| Action | Path | Description |
|---|---|---|
| Create | `crates/routes/Cargo.toml` | Shared route types, traits, URL pattern matching |
| Create | `crates/routes/src/lib.rs` | RoutePlugin, RouteFactCollector, RouteReducer traits |
| Create | `crates/routes/src/types.rs` | RouteFact, RouteEntry, RouteManifest, StaticDirEntry |
| Create | `crates/routes/src/pattern.rs` | URL pattern matching (parameterized routes) |
| Create | `crates/routes/README.md` | Crate documentation |
| Create | `crates/routes-nextjs/Cargo.toml` | Next.js route plugin |
| Create | `crates/routes-nextjs/src/lib.rs` | Filesystem-routing fact collector + reducer |
| Create | `crates/routes-nextjs/README.md` | Crate documentation |
| Create | `crates/routes-remix/Cargo.toml` | Remix route plugin |
| Create | `crates/routes-remix/src/lib.rs` | Flat-file + dot-delimited routing |
| Create | `crates/routes-remix/README.md` | Crate documentation |
| Create | `crates/routes-sveltekit/Cargo.toml` | SvelteKit route plugin |
| Create | `crates/routes-sveltekit/src/lib.rs` | +server.ts convention routing |
| Create | `crates/routes-sveltekit/README.md` | Crate documentation |
| Create | `crates/routes-express/Cargo.toml` | Express/Fastify route plugin |
| Create | `crates/routes-express/src/lib.rs` | Tree-sitter extraction + entry-point traversal |
| Create | `crates/routes-express/README.md` | Crate documentation |
| Create | `crates/routes-hono/Cargo.toml` | Hono route plugin (incl. Cloudflare Workers) |
| Create | `crates/routes-hono/src/lib.rs` | Tree-sitter extraction + entry-point traversal |
| Create | `crates/routes-hono/README.md` | Crate documentation |
| Create | `crates/routes-itty-router/Cargo.toml` | itty-router route plugin (Cloudflare Workers) |
| Create | `crates/routes-itty-router/src/lib.rs` | Tree-sitter extraction + entry-point traversal |
| Create | `crates/routes-itty-router/README.md` | Crate documentation |

### Rust: Cloudflare Workers support (fact collector + resolver)

| Action | Path | Description |
|---|---|---|
| Create | `crates/facts/src/custom/miniflare_worker_ref.rs` | Fact collector: extract `scriptPath` / `modules[].path` from `new Miniflare({...})` |
| Create | `crates/resolver/src/wrangler_config.rs` | Specifier reducer: resolve `cloudflare:workers` → worker entry point via wrangler config |

### TypeScript package (Playwright adapter)

| Action | Path | Description |
|---|---|---|
| Create | `packages/playwright/package.json` | Package manifest with deps |
| Create | `packages/playwright/tsconfig.json` | TypeScript config |
| Create | `packages/playwright/README.md` | Package documentation |
| Create | `packages/playwright/src/index.ts` | Public API exports |
| Create | `packages/playwright/src/types.ts` | Shared type definitions |
| Create | `packages/playwright/src/reporter.ts` | Always-on reporter (record + select) |
| Create | `packages/playwright/src/network-collector.ts` | Request recording (all in-scope origins) |
| Create | `packages/playwright/src/request-classifier.ts` | Classify recorded URLs against manifests |
| Create | `packages/playwright/src/sourcemap-resolver.ts` | .map parsing → chunk manifest |
| Create | `packages/playwright/src/mapping-store.ts` | Append-only mapping read/write |
| Create | `packages/playwright/src/selector.ts` | Selection logic (frontend + backend + static) |
| Create | `packages/playwright/src/path-utils.ts` | URL/path normalization |

### TypeScript package (integration test recorder)

| Action | Path | Description |
|---|---|---|
| Create | `packages/recorder/package.json` | Package manifest with deps |
| Create | `packages/recorder/tsconfig.json` | TypeScript config |
| Create | `packages/recorder/README.md` | Package documentation |
| Create | `packages/recorder/src/index.ts` | Public API + setupFiles entry point |
| Create | `packages/recorder/src/types.ts` | Shared type definitions |
| Create | `packages/recorder/src/channel-recorder.ts` | `diagnostics_channel` subscription (undici + http) |
| Create | `packages/recorder/src/bun-recorder.ts` | Bun `globalThis.fetch` wrapper |
| Create | `packages/recorder/src/mapping-store.ts` | Mapping read/write (shared schema with Playwright adapter) |
| Create | `packages/recorder/src/selector.ts` | Selection logic (route manifest + import graph) |

### Configuration & workspace

| Action | Path | Description |
|---|---|---|
| Update | `Cargo.toml` | Add route crates to workspace members |
| Update | `pnpm-workspace.yaml` | Add packages/playwright, packages/recorder |
