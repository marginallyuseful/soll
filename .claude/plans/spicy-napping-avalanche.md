# Plan: Write Playwright Test Selection Brief

## Context

Feature brief for E2E test selection via Playwright, using sourcemap-derived chunk manifests and network traffic recording.

## Deliverable

Write `docs/briefs/playwright-test-selection.md` with the content below.

## Key design decisions (from Q&A)

| Decision | Choice |
|---|---|
| Runtime | Pure TypeScript package (`packages/playwright/`) |
| Integration | Minimal-integration adapter; zero test code changes target. Exact mechanism (reporter-only, config wrapper, CLI wrapper) to be validated in spike |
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
| Recording primitive | Response observation or request interception; cross-browser, low-overhead, body access for JS/CSS/maps. Exact mechanism to be validated in spike |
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
| Integration test recording | Node.js `diagnostics_channel` (undici + http) for passive HTTP observation in Jest/Vitest/Bun; zero test code changes, one config line. Node 22+ minimum. Exact mechanism to be validated in spike |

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
// playwright.config.ts — add one reporter line
export default defineConfig({
  reporter: [
    ["html"],
    ["@soll/playwright/reporter"],
  ],
});
```

No test file changes. No bundler plugins. No additional build steps.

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

The reporter injects a global fixture that intercepts all in-scope requests. This works in **all browsers** (Chromium, Firefox, WebKit) — no CDP required. The exact recording primitive (response observation via `page.on("response")` / `context.on("response")` vs request interception via `page.route()`) is to be validated in the recording primitive spike.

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

### Recording pseudocode

```typescript
// Exact recording mechanism (route interception vs response observation)
// to be determined by spike. Pseudocode shows the data flow:

async function instrumentPage(page: Page, inScopeOrigins: Set<string>, collector: NetworkCollector): Promise<void> {
  // For each request/response observed on the page:
  //   1. Check if URL is in-scope
  //   2. If in-scope: record URL (origin-stripped path), content type, body (for JS/CSS sourcemaps)
  //   3. If out-of-scope: skip

  // Recording must:
  //   - work in all browsers (Chromium, Firefox, WebKit)
  //   - provide response body access for JS/CSS (sourcemap extraction)
  //   - add minimal overhead
  //   - not perturb application behavior (caching, streaming, SSE)
}
```

### Recording primitive candidates

The exact recording mechanism is to be validated in the recording primitive spike. Candidates:

| Approach | Cross-browser | Overhead | Sourcemap access | Behavioral impact |
|---|---|---|---|---|
| `page.route()` | All browsers | Low (passthrough) | Yes (response body) | May affect caching, streaming, SSE |
| `page.on('response')` / `context.on('response')` | All browsers | None | Yes (response.body()) | Pure observation, no perturbation |
| HAR recording | All browsers | Low | No (separate fetch needed) | None |
| CDP Network events | Chromium only | None | No (separate fetch needed) | None |

Key tradeoffs to resolve in spike:
- `page.on('response')` is least invasive but may have edge cases around response body availability for streaming responses
- `page.route()` gives body access reliably but can perturb caching and streaming behavior
- Response observation may be sufficient for URL recording + selective body reads (JS/CSS only for sourcemap extraction)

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

### Recording primitive: `diagnostics_channel`

Node.js 18+ ships `undici` as the backing for `globalThis.fetch`. Undici publishes every request to a diagnostics channel automatically — zero monkey-patching, zero dependencies:

```typescript
import { subscribe } from 'node:diagnostics_channel';

subscribe('undici:request:create', ({ request }) => {
  // request.origin, request.method, request.path
  // Fires for EVERY fetch() call in the process — purely observational
});
```

For legacy `http.request` / `https.request` clients (axios, got, supertest, node-fetch v2), Node.js 22+ has `http` diagnostics channels. **Minimum supported Node.js version: 22.**

| Layer | Mechanism | Coverage |
|---|---|---|
| `undici` diagnostics channel | Built-in, passive (Node 22+) | `fetch()`, `undici.request()` |
| `http`/`https` diagnostics channel | Built-in, passive (Node 22+) | `http.request()`, `https.request()` |
| Bun fetch wrapper | Preload-injected | `fetch()` in Bun |

### Integration: one config line, zero test code changes

Same model as the Playwright reporter — a config addition, not a test code change:

```typescript
// vitest.config.ts
export default defineConfig({
  test: {
    setupFiles: ['@soll/recorder'],
  },
});

// jest.config.ts
export default {
  setupFiles: ['@soll/recorder'],
};
```

Or zero config via CLI flag:

```bash
node --import @soll/recorder ./node_modules/.bin/vitest
```

### Test ↔ request association

Each test file runs in its own worker (Vitest worker threads / Jest workers). The recorder subscribes to diagnostics channels within the worker process, so all requests are naturally scoped to the current test file. File-level granularity is sufficient since soll's affected-set computation works at the file level.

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

### Bun compatibility

Bun does not use undici and does not support `diagnostics_channel` for HTTP. Recording in Bun requires a `globalThis.fetch` wrapper injected via `--preload`. This is less clean than the Node.js path and needs validation in the spike.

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
4. Static directory is known by convention (e.g., `public/` for Next.js)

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

### Route extraction depth

Route extraction handles two levels of complexity:

1. **Simple direct routes** — `app.get('/orders', getOrders)` where the handler is a direct import or inline function. Statically extractable via tree-sitter.
2. **Composed/mounted sub-routers** — `app.use('/api', apiRouter)` where sub-routers mount at prefixes. Resolved by following the router variable's import to the sub-router file and accumulating path prefixes through the mount chain.

Dynamic route registration (routes generated in loops, computed from config objects, or registered via middleware factories) is **not** statically analyzable. These trigger a `ROUTE_DYNAMIC` diagnostic and the affected routes use conservative fallback.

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

| Framework | Route directory | Document routes | API routes | Server data loading | Static directory |
|---|---|---|---|---|---|
| Next.js App Router | `app/` | `page.tsx` → URL from directory | `route.ts` → URL from directory | Server Components, `generateMetadata`, `generateStaticParams` | `public/` |
| Next.js Pages | `pages/` | `pages/**/*.tsx` → URL from path | `pages/api/**/*.ts` → URL from path | `getServerSideProps`, `getStaticProps` | `public/` |
| Remix | `app/routes/` | Route modules with `default` export | Route modules with `action` export | `loader`, `action` exports in route modules | `public/` |
| SvelteKit | `src/routes/` | `+page.svelte` + `+page.server.ts` | `+server.ts` → URL from directory | `+page.server.ts` `load` function, `+layout.server.ts` | `static/` |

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
    /// Diagnostics from route extraction.
    pub diagnostics: Vec<RouteDiagnostic>,
}

pub struct RouteEntry {
    /// URL pattern (e.g., "/api/orders/:id").
    pub pattern: RoutePattern,
    /// Git-root-relative path to the handler file.
    pub handler_file: FileId,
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

### SSR / server-side data loading

Client sourcemaps alone are **insufficient** for server-only route logic. In frameworks like Next.js App Router and Remix:

- **Server Components** may never appear in client bundles — the client receives rendered HTML, not the component source
- **Remix loaders/actions** execute server-side; the client chunk only contains the component, not the data-loading code
- **`server-only` imports** are explicitly excluded from client bundles

Route plugins address this by mapping **document routes** (not just API routes) to their route module files. When a test navigates to `GET /checkout`, the route manifest maps it to `app/checkout/page.tsx`. Soll's import graph then computes the transitive closure from that file, covering:

- Server Component code
- Data-loading functions (loaders, actions, `generateMetadata`, etc.)
- Server-only utility imports (DB clients, auth checks)
- Layout files in the route hierarchy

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

### Fixture injection for page.route()

The reporter needs to instrument pages with route interception. This is done via a **Playwright fixture** that the reporter automatically registers. The fixture hooks into page creation:

```typescript
// The reporter registers this fixture automatically via Playwright's config
// Users don't need to modify their test files

// In practice, the reporter uses Playwright's `use` config to inject:
// projects[].use._sollCollector = new NetworkCollector()

// The fixture then wraps every page with recording instrumentation.
// Exact mechanism (page.route vs page.on("response")) determined by spike.
// See "In-scope origin resolution" in Layer 2 for scope filtering.
```

**Implementation detail**: Playwright reporters cannot directly inject fixtures. The recommended pattern is to ship both a reporter AND a fixture file. Users add the reporter; the reporter's `onBegin` modifies the project config to include the fixture. Alternatively, use Playwright's `globalSetup` to register route handlers.

This is a design area that needs prototyping — the exact mechanism for injecting `page.route()` from a reporter depends on Playwright's extension API capabilities. The brief should note this as requiring a proof-of-concept spike.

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
| CSS modules / Tailwind / PostCSS | CSS sourcemaps map output CSS back to source .css/.scss files. Intercepted by `page.route('**/*')`. **Productive limitation**: CSS sourcemaps should be enabled for CSS change tracking. |
| Static assets (images, fonts, SVG) | Tracked via widened `page.route('**/*')` interception. Asset URLs mapped to files in static directories (public/, static/) via route manifest's `StaticDirEntry`. Unmapped asset URLs emit `STATIC_UNMAPPED` diagnostic. |
| HMR artifacts in dev mode | Filter: ignore URLs matching HMR patterns (`/@vite/client`, `__webpack_hmr`, `hot-update.js`). |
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
| Server-side code changes (API routes, handlers) | Low | Route plugin architecture maps HTTP requests → handler files → soll import graph transitive closure. Conservative fallback for unmapped routes. |
| Server-side code with dynamic route registration | Medium | Routes registered in loops or from config objects cannot be statically extracted. `ROUTE_DYNAMIC` diagnostic emitted. Tests hitting those routes use conservative fallback. |
| SSR / data-loading code (Server Components, loaders) | Low | Page file captured via sourcemap manifest; soll's transitive closure covers server-side imports from the same file. |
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
   * URL patterns matching HMR/dev-server infrastructure to ignore.
   * @default ["**/@vite/**", "**/__webpack_hmr/**", "**/*.hot-update.*"]
   */
  hmrPatterns?: string[];
}
```

### User-facing setup

```typescript
// playwright.config.ts — single line addition
import { defineConfig } from "@playwright/test";

export default defineConfig({
  reporter: [
    ["html"],
    ["@soll/playwright/reporter", {
      // All optional, sensible defaults
      alwaysRun: ["**/visual-*.spec.ts"],
    }],
  ],
});
```

**No test file changes. No bundler plugins. No CLI commands.**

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

### Spikes

All spikes must complete before implementation begins. Each spike produces a written finding that updates this brief with resolved design decisions or identified constraints.

---

#### Spike 1: Playwright Integration Mechanism

**Risk:** The brief targets zero test-code changes and minimal config. Whether this is achievable depends on Playwright's extension APIs, which are primarily designed for observation (reporters) not mutation (skipping tests, injecting instrumentation).

**Goal:** Prove how test selection and request recording can be attached to Playwright without requiring users to modify test files or import custom test fixtures.

**Scope:**

1. **Test selection** — Can a reporter or config wrapper reliably prevent unaffected tests from running?
   - Try: `test.skip()` from reporter `onTestBegin` — does it work? Is it too late (test already scheduled/started)?
   - Try: Filtering the test list in `onBegin` by mutating the suite
   - Try: Config wrapper that generates `--grep` / `--project` / test file list before invoking Playwright
   - Try: Custom `test.extend()` fixture that checks selection state
   - Measure: overhead of each approach, compatibility with sharding, compatibility with retries

2. **Request recording instrumentation** — Can a reporter inject recording hooks without test-file changes?
   - Try: Reporter modifies project config in `onBegin` to include a fixture file that instruments pages
   - Try: `globalSetup` / `globalTeardown` for setup/teardown of recording state
   - Try: Automatic fixture registration via Playwright's `use` config
   - Try: Custom test re-export (`import { test } from "@soll/playwright/test"`) as fallback

3. **Recording attachment** — How does recorded data flow from the fixture back to the reporter?
   - Try: Test attachments (`testInfo.attach()`)
   - Try: Shared in-memory state via a global singleton
   - Try: Temp file per test, collected in `onEnd`

**Success criteria:**
- At least one approach works for both selection and recording without modifying test files
- The approach works across Chromium, Firefox, WebKit
- The approach works with sharding (`--shard=1/N`)
- The approach works with retries (`--retries=N`)
- If zero-test-change integration is not possible, document the minimal required change and its UX impact

**Deliverable:** Written finding with recommended integration approach, code samples, and any constraints discovered. Updates the "Integration" row in the key design decisions table.

**Estimated effort:** 2-3 days

---

#### Spike 2: Recording Primitive Selection

**Risk:** `page.route()` provides response body access (needed for inline sourcemap extraction) but may perturb application behavior (caching, streaming, SSE). `page.on('response')` is purely observational but may have limitations around response body availability.

**Goal:** Determine whether response observation or request interception is the better recording primitive.

**Scope:**

1. **`page.on('response')` / `context.on('response')`**
   - Can `response.body()` reliably access JS/CSS response bodies for sourcemap extraction?
   - Does it work for streaming responses, chunked transfer encoding, gzip/br compression?
   - Does it work across all three browser engines?
   - Can it observe all request types (document, script, stylesheet, image, fetch/XHR)?

2. **`page.route()` with passthrough**
   - Does `route.fetch()` + `route.fulfill()` change caching behavior?
   - Does it break SSE / WebSocket upgrade / streaming responses?
   - What is the per-request overhead vs pure observation?
   - Does it affect `Set-Cookie` headers or CORS?

3. **Hybrid approach**
   - Use `page.on('response')` for URL recording (all request types)
   - Use selective `page.route()` only for JS/CSS where body access is needed for sourcemaps
   - Measure complexity vs pure approaches

**Success criteria:**
- Chosen primitive can record URLs for all in-scope request types
- Body access works for JS/CSS (sourcemap extraction)
- No observable behavioral impact on application under test
- Works in all three browser engines

**Deliverable:** Written finding with benchmark data, edge case results, and recommended primitive. Updates the "Recording primitive" row in the key design decisions table.

**Estimated effort:** 1-2 days

---

#### Spike 3: Server-Side Route Coverage (Document Routes)

**Risk:** Client sourcemaps alone miss server-only code (Server Components, Remix loaders, server-only imports). Route plugins must map document navigations to route modules. The coverage model needs validation on real framework code.

**Goal:** Prove that route plugins can map document routes to route modules and that soll's import graph covers server-side transitive dependencies.

**Scope:**

1. **Next.js App Router**
   - Scaffold a Next.js app with Server Components, `generateMetadata`, server-only utilities
   - Build the route manifest: `GET /checkout` → `app/checkout/page.tsx`
   - Run `soll inspect app/checkout/page.tsx` — verify transitive deps include server-only imports
   - Verify: changing a server-only utility (e.g., `lib/db.ts` imported only by the Server Component) is reachable via the route manifest + import graph
   - Verify: the client sourcemap for `/checkout` does NOT contain `app/checkout/page.tsx` (confirming the gap that route plugins fill)

2. **Remix**
   - Scaffold a Remix app with loaders, actions, and shared server utilities
   - Build the route manifest: `GET /orders` → `app/routes/orders.tsx`
   - Verify: loader dependencies (DB calls, auth checks) are in soll's transitive closure from the route module
   - Verify: the client chunk for the route does NOT include loader code

3. **Gap analysis**
   - For each framework: which server-side constructs appear in client sourcemaps vs which don't?
   - Document the precise gap that route plugins fill
   - Identify any server-side constructs that are NOT reachable via route module → import graph (e.g., middleware applied at the framework level, not imported by route modules)

**Success criteria:**
- Route manifest correctly maps document URLs to route module files for Next.js and Remix
- soll's import graph from the route module covers server-only transitive deps
- The gap between "what client sourcemaps see" and "what the server executes" is precisely documented
- Any unreachable server-side constructs are identified and documented as known limitations

**Deliverable:** Written finding with coverage analysis per framework, example dependency chains, and identified gaps. May add entries to the "Out of Scope" or "Edge Cases" tables.

**Estimated effort:** 2-3 days

---

#### Spike 4: Explicit Route Extraction Accuracy

**Risk:** Static extraction of Express/Hono/itty-router route patterns via tree-sitter may miss routes or produce false positives. The coverage of "level 1" (simple direct routes) and "level 2" (composed sub-routers) needs empirical validation.

**Goal:** Measure what percentage of routes are statically extractable from real-world Express, Hono, and itty-router codebases.

**Scope:**

1. **Corpus selection** — identify 3-5 open-source projects per framework:
   - Express: projects with moderate complexity (10-50 routes), sub-router usage, middleware
   - Hono: projects including Cloudflare Workers deployments
   - itty-router: projects including Cloudflare Workers, both `Router()` and `AutoRouter()` usage, nested router composition
   - Mix of: simple flat route files, multi-file router composition, middleware chains

2. **Extraction prototype**
   - Implement a minimal tree-sitter-based route extractor for Express `.get()/.post()/.use()/.route()`
   - Implement a minimal tree-sitter-based route extractor for Hono `.get()/.post()/.use()/.route()/.basePath()`
   - Implement a minimal tree-sitter-based route extractor for itty-router `.get()/.post()/.all()/.handle()`
   - Run against each project in the corpus

3. **Measurement**
   - For each project, manually enumerate all routes (ground truth)
   - Compare: how many routes did the extractor find? How many did it miss? How many false positives?
   - Categorize misses: level 1 (simple), level 2 (composed), level 3 (dynamic — expected miss)
   - Report: extraction rate for level 1, level 2, and overall

4. **Sub-router mount chain validation**
   - For projects using `app.use('/prefix', router)`, validate that the reducer correctly accumulates prefixes
   - Test nested mounts: `app.use('/api', apiRouter)` where `apiRouter.use('/orders', ordersRouter)`

**Success criteria:**
- Level 1 (simple direct routes): ≥95% extraction rate
- Level 2 (composed sub-routers): ≥80% extraction rate
- False positive rate: <5%
- Dynamic routes (level 3) correctly trigger `ROUTE_DYNAMIC` diagnostic rather than silent miss

**Deliverable:** Written finding with per-project extraction rates, categorized misses, and recommendations for which patterns to support in v1 vs defer. May adjust the "Route extraction depth" section.

**Estimated effort:** 3-4 days

---

#### Spike 5: Node.js Diagnostics Channel Recording

**Risk:** `diagnostics_channel` for `undici` and `http` is the proposed recording primitive for integration tests (Jest/Vitest/Bun). The channel APIs are stable in Node 22+, but their completeness for all HTTP client patterns (streaming, WebSocket upgrade, SSE) and their behavior under test runner concurrency models need validation. Bun lacks `diagnostics_channel` entirely and needs a separate approach.

**Goal:** Prove that passive HTTP observation via `diagnostics_channel` can record all in-scope requests from integration tests without test code changes, across Jest, Vitest, and Bun.

**Scope:**

1. **`undici` diagnostics channel (Node 22+)**
   - Subscribe to `undici:request:create` — does it fire for all `fetch()` calls?
   - Does it provide origin, method, and path reliably?
   - Does it fire for streaming responses, SSE, WebSocket upgrade attempts?
   - What is the event payload shape? Is it stable across Node 22/24?

2. **`http`/`https` diagnostics channel (Node 22+)**
   - Subscribe to `http.client.request.start` — does it fire for `http.request()`, `https.request()`?
   - Does it cover axios, got, supertest, node-fetch v2?
   - What is the event payload shape?

3. **Test runner concurrency**
   - Vitest: each test file runs in a worker thread — does subscribing in the worker capture only that worker's requests?
   - Jest: each test file runs in a worker — same question
   - Verify no cross-worker leakage of recorded requests

4. **Bun compatibility**
   - Confirm Bun does not support `diagnostics_channel` for HTTP
   - Prototype a `globalThis.fetch` wrapper injected via `--preload`
   - Verify the wrapper captures all `fetch()` calls without perturbing behavior
   - Verify the wrapper works with Bun's test runner

5. **setupFiles integration**
   - Verify that a `setupFiles` entry in Vitest/Jest config is sufficient to activate recording
   - Verify the recorder can identify the current test file from within `setupFiles` context
   - Verify cleanup/flush happens reliably at worker teardown

**Success criteria:**
- `diagnostics_channel` captures all `fetch()` and `http.request()` calls in Node 22+
- Per-worker isolation: no cross-contamination of recorded requests between test files
- Bun `--preload` wrapper captures all `fetch()` calls
- A single `setupFiles` entry activates recording without any test code changes
- Overhead is negligible (<5ms per test file)

**Deliverable:** Written finding with recommended recording approach per runtime (Node.js, Bun), event payload documentation, concurrency model validation, and any constraints discovered. Updates the "Integration test recording" row in the key design decisions table.

**Estimated effort:** 2-3 days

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
