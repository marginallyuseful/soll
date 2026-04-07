# Plan: Write Playwright Test Selection Brief

## Context

Feature brief for E2E test selection via Playwright, using sourcemap-derived chunk manifests and network traffic recording.

## Deliverable

Write `docs/briefs/playwright-test-selection.md` with the content below.

## Key design decisions (from Q&A)

| Decision | Choice |
|---|---|
| Runtime | Pure TypeScript package (`packages/playwright/`) |
| Integration | Reporter + global fixture (zero test code changes) |
| Server coverage | Deferred to v2 |
| Framework | Framework-agnostic (any bundler with sourcemaps) |
| Reporter model | Always-on hybrid (every run records + selects) |
| Primary mapping | Bundler sourcemap manifest (chunk→source, 100% complete) |
| Secondary mapping | V8 coverage refinement (deferred to v2) |
| Script tracking | `page.route()` interception (cross-browser) |
| Pruning | Content-hash invalidation |
| Sharding | Append-only store, union on read |
| Changed files | Auto-detect from git |
| Staleness | No run-all fallback; always select |
| Cold start | First run = full run, builds mapping |
| Uncovered files | Zero tests selected (accept gap) |
| Cache | Separate .filescope/playwright/ directory, machine-agnostic |
| Productive limitation | Sourcemaps must be enabled |

---

# Brief: Playwright Test Selection via Sourcemap Manifests and Network Recording

## Problem Statement

FileScope's Jest adapter works because Jest tests directly `import` application source files, creating static edges in the import graph. A change to `src/utils/format.ts` produces a path in the DAG to `format.test.ts`, and the affected-set BFS finds it.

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

This mapping is **provably complete** within the bundled scope: if a source file is in a chunk, and a test loads that chunk, the test depends on that file. No runtime profiling needed. No non-determinism. Works in all browsers.

**The productive limitation**: sourcemaps must be enabled for the build that serves E2E tests. This is already good practice for debugging, error tracking, and performance profiling.

## Desired Outcome

### Setup (one-time)

```typescript
// playwright.config.ts — add one reporter line
export default defineConfig({
  reporter: [
    ["html"],
    ["@file-scopr/playwright/reporter"],
  ],
});
```

No test file changes. No bundler plugins. No additional build steps.

### First run (cold start — full run, builds mapping)

```bash
npx playwright test
# All tests run. Reporter records network traffic.
# Sourcemaps parsed. Mapping built and written to .filescope/playwright/mapping.json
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
BUILD TIME (deterministic, complete)
======================================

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
      ],
      "assets/vendor-c3d4.js": [
        "node_modules/react/...",   // filtered out
      ]
    }


TEST TIME (per-test network recording)
========================================

  Playwright test runs
        |
        v
  page.route('**/*.{js,css}') interception (cross-browser)
    Record every script/stylesheet URL loaded per test
    No V8 profiling, no CDP, works in Firefox/WebKit
        |
        v
  Per-test URL log
    {
      "e2e/checkout.spec.ts": [
        "http://localhost:3000/assets/checkout-a1b2.js",
        "http://localhost:3000/assets/main-e5f6.css"
      ]
    }
        |
        v
  URL → chunk mapping (strip origin, match to manifest)
        |
        v
  Test → Source File mapping (union of all chunks' source files)
    {
      "e2e/checkout.spec.ts": [
        "src/pages/checkout.tsx",
        "src/components/CheckoutForm.tsx",
        "src/lib/cart.ts"
      ]
    }


SELECTION (per CI/local run)
==============================

  Changed files (auto-detected from git)
    e.g., src/lib/cart.ts
        |
        v
  Reverse lookup: which tests map to this file?
    src/lib/cart.ts → e2e/checkout.spec.ts
        |
        v
  Union with static graph results (test infrastructure changes)
    page objects, fixtures, helpers → existing FileScope import graph
        |
        v
  Add unconditional selections:
    - New tests (not in mapping)
    - Tests whose own content changed
        |
        v
  Selected tests: [e2e/checkout.spec.ts]
  Skipped tests: [e2e/login.spec.ts, e2e/admin.spec.ts]
```

## Package Structure

New TypeScript package: `@file-scopr/playwright` at `packages/playwright/`.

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
- `@file-scopr/native` (workspace) — static import graph, git operations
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

All resolved source paths normalized to git-root-relative format (consistent with FileScope core):

```typescript
function normalizeToGitRelative(resolved: string, gitRoot: string): string | null {
  const absolute = path.resolve(resolved);
  if (!absolute.startsWith(gitRoot + path.sep) && absolute !== gitRoot) return null;
  return path.relative(gitRoot, absolute).split(path.sep).join("/");
}
```

## Layer 2: Network Traffic Recording (test → chunks loaded)

### page.route() interception

The reporter injects a global fixture that intercepts all JS and CSS requests via Playwright's `page.route()` API. This works in **all browsers** (Chromium, Firefox, WebKit) — no CDP required.

```typescript
// Injected by the reporter via a global auto-fixture
async function instrumentPage(page: Page, collector: NetworkCollector): Promise<void> {
  // Intercept JS and CSS requests to record which assets are loaded
  await page.route("**/*.{js,mjs,cjs,css}", async (route) => {
    const url = route.request().url();
    const response = await route.fetch(); // pass through to server
    const body = await response.body();

    collector.recordAsset(url, body); // store URL + body for sourcemap extraction
    await route.fulfill({ response });
  });
}
```

### Why page.route() and not other approaches

| Approach | Cross-browser | Overhead | Sourcemap access |
|---|---|---|---|
| `page.route()` | All browsers | Low (passthrough) | Yes (response body available) |
| HAR recording | All browsers | Low | No (would need separate fetch) |
| CDP Network events | Chromium only | None | No (separate fetch needed) |
| `page.on('response')` | All browsers | None | Yes (response.body()) |

`page.route()` is chosen because it provides both URL recording AND response body access (needed for inline sourcemap extraction) in a single interception point. The response is passed through unchanged — no modification to the application's behavior.

### Multi-context handling

| Browser construct | Recording approach |
|---|---|
| Multiple pages in same context | Each page gets its own `page.route()` via `context.on('page')` listener |
| Multiple browser contexts per test | Each context instrumented independently |
| iframes (same-origin) | Requests go through parent page's route handler |
| iframes (cross-origin) | Separate page context, needs its own instrumentation. Best-effort in v1. |
| Popup windows | Caught by `context.on('page')` listener automatically |
| Web Workers | Worker script URL recorded if loaded via interceptable request. Import scripts within workers are NOT intercepted. v1 limitation. |
| Service Workers | Out of scope v1 |

### Handling retries

When Playwright retries a test (on failure), network traffic from ALL attempts is unioned. A retry may load different chunks (e.g., due to server-side caching differences), and the union captures the broadest possible mapping.

## Layer 3: Hybrid Static + Dynamic Analysis

The adapter combines two information sources:

| Change type | Detection method | Rationale |
|---|---|---|
| Application source code (`src/**`) | Sourcemap manifest + network recording | No static import from test to app source |
| Test infrastructure (page objects, fixtures, helpers) | Static import graph (existing FileScope) | Tests DO `import` these files |
| Test file itself changed | Always run | The test's behavior changed |
| New test file (not in mapping) | Always run | No mapping data exists |
| Playwright config changed | Configurable trigger (see config section) | Config affects all test behavior |
| Bundler config changed | Configurable trigger | Build output changes |

### Integration with existing NAPI bindings

```typescript
function selectTests(options: SelectOptions): SelectResult {
  const { gitRoot, changedFiles, allTests } = options;
  const store = MappingStore.load(gitRoot);

  // 1. Sourcemap manifest lookup: changed file → tests that loaded chunks containing it
  const manifestAffected = store.getTestsForSourceFiles(changedFiles);

  // 2. Static graph: test infrastructure (page objects, helpers) changes
  const scope = new FileScope({ root: gitRoot });
  const staticAffected = new Set(
    scope.getAffectedFiles(changedFiles).affectedFiles.map(f => f.path)
  );

  // 3. Union + unconditional selections
  const selected = new Set<string>();
  const mappedTests = store.getAllMappedTests();

  for (const test of allTests) {
    const rel = toGitRelative(test, gitRoot);
    if (
      manifestAffected.has(rel) ||       // chunk containing changed file was loaded by this test
      staticAffected.has(rel) ||          // test imports changed infrastructure
      !mappedTests.has(rel) ||            // new test, no mapping
      store.isTestContentChanged(rel)     // test file itself was modified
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

## Reporter Design: Always-On Hybrid

A single Playwright reporter that ALWAYS does both jobs on every run:
1. **Select**: skip unaffected tests based on existing mapping
2. **Record**: collect network traffic from tests that DO run, update the mapping

This means the mapping is continuously refreshed. No separate "training" step. No staleness concerns.

```typescript
import type { Reporter, FullConfig, Suite, TestCase, TestResult } from "@playwright/test/reporter";

export default class FileScoprReporter implements Reporter {
  private store: MappingStore;
  private selector: TestSelector;
  private gitRoot: string;
  private changedFiles: string[];

  onBegin(config: FullConfig, suite: Suite): void {
    // 1. Resolve git root via @file-scopr/native
    // 2. Auto-detect changed files from git (vs base branch)
    // 3. Load existing mapping from .filescope/playwright/
    // 4. Compute selection (which tests to skip)
    // 5. Store selection decision for use in onTestBegin
  }

  onTestBegin(test: TestCase, result: TestResult): void {
    // If test is not in selected set: call test.skip()
    // Otherwise: test runs normally, network recording active
  }

  onTestEnd(test: TestCase, result: TestResult): void {
    // Collect recorded network URLs from this test's attachments
    // Resolve sourcemaps → source files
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
// projects[].use._fileScoprCollector = new NetworkCollector()

// The fixture then wraps every page:
async function autoInstrumentPage(page: Page, collector: NetworkCollector) {
  await page.route("**/*.{js,mjs,cjs,css}", async (route) => {
    const url = route.request().url();
    const response = await route.fetch();
    const body = await response.body();
    collector.recordAsset(url, body);
    await route.fulfill({ response });
  });
}
```

**Implementation detail**: Playwright reporters cannot directly inject fixtures. The recommended pattern is to ship both a reporter AND a fixture file. Users add the reporter; the reporter's `onBegin` modifies the project config to include the fixture. Alternatively, use Playwright's `globalSetup` to register route handlers.

This is a design area that needs prototyping — the exact mechanism for injecting `page.route()` from a reporter depends on Playwright's extension API capabilities. The brief should note this as requiring a proof-of-concept spike.

## Storage: Append-Only Mapping

### Location

`.filescope/playwright/mapping.json` — machine-agnostic (all paths are git-root-relative).

This directory should be cached across CI runs (GitHub Actions cache, etc.) and can be shared between team members.

### Format

```typescript
interface MappingFile {
  /** Schema version for forward compatibility. */
  schemaVersion: 1;
  /** Per-test mapping entries. Append-only: new runs add/update entries. */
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
  /** Script URLs loaded during the test (for debugging / re-resolution). */
  loadedScripts: string[];
  /** Whether all loaded scripts had resolvable sourcemaps. */
  fullyResolved: boolean;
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

### Sharding support

When Playwright runs sharded across N machines, each shard writes its own mapping updates. The store supports this via:

1. Each shard writes to a shard-specific file: `.filescope/playwright/mapping-shard-{N}.json`
2. On read, the selector loads ALL shard files and unions entries per test
3. If a test appears in multiple shards (e.g., re-run across shards), take the most recently updated entry
4. An optional merge step combines shard files into a single `mapping.json` after all shards complete

### Content-hash invalidation (pruning)

Entries are pruned when **both** the test file AND a source file have changed since the entry was written:

```typescript
function shouldPrune(entry: TestMappingEntry, currentTestHash: string): boolean {
  // If the test file itself hasn't changed, keep the entry
  // (the test's behavior is the same, so its dependencies are likely the same)
  if (entry.testContentHash === currentTestHash) return false;

  // Test changed. Check if all source files also changed.
  // If ALL source files changed, the entry is fully stale — prune it.
  // If SOME source files are unchanged, the entry still has value — keep it.
  const allSourcesChanged = entry.sourceFiles.every(
    sf => getCurrentContentHash(sf.path) !== sf.contentHash
  );
  return allSourcesChanged;
}
```

This is conservative: an entry is only pruned when there's strong evidence the relationship is no longer valid (everything involved changed). Partially-stale entries are kept because the structural relationship (test loads chunk containing file) typically survives code changes.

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
| CSS modules / Tailwind / PostCSS | CSS sourcemaps map output CSS back to source .css/.scss files. `page.route('**/*.css')` intercepts CSS loads. **Productive limitation**: CSS sourcemaps should be enabled for CSS change tracking. |
| Asset imports (images, fonts, SVG) | Not tracked via JS/CSS interception. Changes to static assets are NOT in the mapping. v1 limitation. Tests depending on specific asset content should use `alwaysRun` config. |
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

### False negatives (the critical concern)

The sourcemap manifest approach is **provably complete for bundled code**: if a source file is in a chunk's sourcemap, and a test loads that chunk, the mapping exists. False negatives can only arise from:

| False negative source | Likelihood | Mitigation |
|---|---|---|
| Server-side code changes (API routes, SSR, middleware) | Medium | v1 limitation. Server-side coverage is v2. Document clearly. API route files can be added to `alwaysRun`. |
| Inline scripts (embedded in HTML) | Low | Rare in modern apps. Inline scripts should be moved to external files. |
| Dynamic script injection (`document.createElement('script')`) | Low | URL appears in network traffic if fetched. Only missed if constructed from data URL or blob. |
| Third-party script changes | N/A | Filtered out (not in project source). |
| Environment variable changes affecting runtime behavior | Low | `configTriggers` includes `.env*` files. |
| Database schema/seed data changes | Low | Not a source file concern. Out of scope. |

**The productive limitation that makes this secure**: sourcemaps must be enabled. With sourcemaps, the chunk→source mapping is complete and deterministic. Without sourcemaps, the system gracefully degrades to URL-based heuristics but is not guaranteed complete.

## Configuration

```typescript
interface FileScoprPlaywrightConfig {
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
   * @default ".filescope/playwright"
   */
  storageDir?: string;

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
    ["@file-scopr/playwright/reporter", {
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
// @file-scopr/playwright

/** Always-on Playwright reporter: records network traffic + selects tests. */
export { default as FileScoprReporter } from "./reporter";

/** Programmatic test selection (for advanced CI integration). */
export { selectTests, type SelectOptions, type SelectResult } from "./selector";

/** Mapping store access (for tooling / debugging). */
export { MappingStore, type MappingFile, type TestMappingEntry } from "./mapping-store";

/** Sourcemap resolution (for tooling / debugging). */
export { SourcemapResolver } from "./sourcemap-resolver";
```

### package.json

```json
{
  "name": "@file-scopr/playwright",
  "version": "0.1.0",
  "main": "dist/index.js",
  "types": "dist/index.d.ts",
  "exports": {
    ".": "./dist/index.js",
    "./reporter": "./dist/reporter.js"
  },
  "dependencies": {
    "@file-scopr/native": "workspace:*",
    "@jridgewell/trace-mapping": "^0.3.0"
  },
  "peerDependencies": {
    "@playwright/test": ">=1.40.0"
  }
}
```

## Verification

### Unit tests

| Module | What to verify |
|---|---|
| `sourcemap-resolver` | Inline sourcemaps, external .map, chained maps, sourceRoot normalization, protocol stripping, git-relative conversion, missing sourcemaps, URL heuristic fallback |
| `mapping-store` | Write/read roundtrip, append semantics, shard file merging, content-hash pruning, deleted test cleanup |
| `selector` | Manifest + static union, new test inclusion, always-run patterns, config triggers, test-content-change detection |
| `network-collector` | URL recording, response body capture, deduplication, multi-page aggregation |
| `path-utils` | URL→chunk path, git-relative normalization, protocol stripping |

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

### Spike: Reporter fixture injection

Before full implementation, prototype how the reporter injects `page.route()` interception without test code changes. This is the highest-risk design area. Options to prototype:
1. Reporter modifies project config in `onBegin` to add a fixture file
2. `globalSetup` that registers route handlers
3. Custom Playwright `use` config injected by reporter

## Out of Scope (v1)

| Feature | Rationale | Future |
|---|---|---|
| Server-side coverage (Node.js V8) | Requires instrumenting dev server | v2 |
| V8 coverage refinement (narrow within chunks) | Manifest-only is correct, just coarser | v2 |
| Service Worker tracking | Limited API | v2 |
| Cross-origin iframe tracking | Security restrictions | v2 |
| Inline script tracking | Rare in modern apps | v2 |
| Web Worker `importScripts()` tracking | Not interceptable via page.route | v2 |
| Static asset change tracking (images, fonts) | Not in JS/CSS interception | v2 |
| Automatic sourcemap verification | Validate that sourcemaps are present/correct | v2 |
| Remote/shared mapping cache | Requires network infrastructure | v2+ |

## File Manifest

| Action | Path | Description |
|---|---|---|
| Create | `packages/playwright/package.json` | Package manifest with deps |
| Create | `packages/playwright/tsconfig.json` | TypeScript config |
| Create | `packages/playwright/README.md` | Package documentation |
| Create | `packages/playwright/src/index.ts` | Public API exports |
| Create | `packages/playwright/src/types.ts` | Shared type definitions |
| Create | `packages/playwright/src/reporter.ts` | Always-on reporter (record + select) |
| Create | `packages/playwright/src/network-collector.ts` | page.route() interception |
| Create | `packages/playwright/src/sourcemap-resolver.ts` | .map parsing → chunk manifest |
| Create | `packages/playwright/src/mapping-store.ts` | Append-only mapping read/write |
| Create | `packages/playwright/src/selector.ts` | Selection logic |
| Create | `packages/playwright/src/path-utils.ts` | URL/path normalization |
| Update | `pnpm-workspace.yaml` | Add packages/playwright |
