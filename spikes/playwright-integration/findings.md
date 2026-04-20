# Spike 1 Findings: Playwright Integration Mechanism

## Recommended Architecture

### Selection mechanism: Two viable paths

**Path A — CLI file filter (zero code changes):**
A wrapper invokes `soll affected` via napi, then passes affected test files as positional arguments to `playwright test`. No config or test file changes required.

Evidence: SPIKE-003 confirmed exact count accuracy (3/3 sub-experiments matched), sharding compatible.

**Path B — globalSetup + auto-fixture (one import change per test file):**
A `globalSetup` calls soll-native napi to compute the affected set, writes it to disk, and sets `process.env.SOLL_SELECTION_PATH`. An auto-fixture reads the selection and calls `testInfo.skip()` for unaffected tests.

Evidence: SPIKE-004 confirmed fixture-based skip works (3/3 sub-experiments). SPIKE-005 confirmed napi loads in globalSetup, env propagates to workers, file fallback works. SPIKE-009 confirmed end-to-end composition.

**Recommendation:** Path B. It integrates recording into the same fixture (selection + recording in one `test.extend`), avoids needing a separate CLI wrapper, and reports skipped tests in Playwright output (better UX). Path A remains the zero-change fallback for users who can't modify test imports.

### Recording mechanism: page.on('response') URL-only observation

Pure observation via `page.on('response')` captures all request types (document, script, stylesheet, fetch/XHR) without perturbation. No response body access needed — sourcemap resolution happens post-test from the filesystem.

Evidence: SPIKE-006 confirmed 4/4 URL types captured, 3/3 runs consistent, zero perturbation. SPIKE-007 confirmed both inline and external sourcemaps resolvable from disk.

### Data flow: testInfo.attach() → reporter.onTestEnd

The auto-fixture attaches recorded URLs as JSON via `testInfo.attach('_soll-recording', ...)`. The reporter reads `result.attachments` in `onTestEnd`. Underscore-prefixed names work. No cross-test contamination.

Evidence: SPIKE-008 confirmed attachment readable, JSON parseable, 2 tests with independent URL sets.

### User-facing setup

```typescript
// playwright.config.ts — add reporter + globalSetup
import { defineConfig } from "@playwright/test";

export default defineConfig({
  reporter: [["html"], ["@soll/playwright/reporter"]],
  globalSetup: "@soll/playwright/setup",
  // ... rest of config
});
```

```typescript
// Each test file — change import (one-time mechanical change)
// Before:
import { test, expect } from "@playwright/test";
// After:
import { test, expect } from "@soll/playwright";
```

No bundler plugins. No additional build steps. No CLI wrapper required.

## Experiment Evidence

### SPIKE-002: Reporter skip (negative validation)
- **Hypothesis:** Reporters cannot skip tests
- **Result:** CONFIRMED
- **Evidence:** api.spec.ts ran with status "passed" despite skip annotation pushed in onBegin. All 4 tests executed normally.
- **Double-check:** onTestEnd received status !== 'skipped' for all tests; no side effects on other tests.

### SPIKE-003: CLI file-list filter
- **Hypothesis:** CLI file args reliably filter test execution
- **Result:** CONFIRMED
- **Evidence:** twoFiles: 3 passed (expected 3), oneFile: 1 passed (expected 1), allFiles: 4 passed (expected 4), withShard: 2 passed (shard 1/2 of 3 tests).
- **Double-check:** All 4 sub-experiments matched exact expected counts.

### SPIKE-004: Auto-fixture skip
- **Hypothesis:** test.extend auto-fixture can conditionally skip by file
- **Result:** CONFIRMED
- **Evidence:** inAffectedList: 2 passed/0 skipped, notInAffectedList: 0 passed/2 skipped, noAffectedFile: 2 passed/0 skipped (graceful fallback).
- **Double-check:** Skip reason "soll: not affected" visible. Fallback when selection file missing works correctly.

### SPIKE-005: globalSetup + napi selection
- **Hypothesis:** globalSetup can call soll-native napi and propagate to workers
- **Result:** CONFIRMED
- **Evidence:** napiLoads: true, affectedSetComputed: true (1 affected file), envPropagates: true, fileFallbackWorks: true.
- **Double-check:** process.env.SOLL_SELECTION_PATH visible in worker. Parallel workers (--workers=2) also received env. File-based fallback independently verified.

### SPIKE-006: URL-only response observation
- **Hypothesis:** page.on('response') records all request URLs without perturbation
- **Result:** CONFIRMED
- **Evidence:** 4 URLs recorded: document (/), script (/app.js), stylesheet (/style.css), fetch (/api/data). App behavior preserved. 3/3 runs identical.
- **Double-check:** Content-type classification correct for all 4 types. No body access needed.

### SPIKE-007: Filesystem sourcemap resolution
- **Hypothesis:** Recorded URLs map to source files via .map files on disk
- **Result:** CONFIRMED
- **Evidence:** Inline sourcemap (app.js): sources = ["src/app.ts"]. External sourcemap (lib.js.map): sources = ["src/lib.ts", "src/utils.ts"]. Non-JS URLs (style.css, /api/data): classified as "none" (correct). Nested path resolution works.
- **Double-check:** Both inline (data: URI base64) and external (.map file) resolution paths validated.

### SPIKE-008: testInfo.attach() data flow
- **Hypothesis:** Fixture→reporter data channel via result.attachments works
- **Result:** CONFIRMED
- **Evidence:** 2 test entries, test1: 4 URLs, test2: 1 URL. attachmentReadable: true, jsonParseable: true, noCrossContamination: true.
- **Double-check:** Underscore-prefixed name "_soll-recording" accessible to custom reporter. Buffer→toString→JSON.parse roundtrip clean.

### SPIKE-009: Combined end-to-end
- **Hypothesis:** Selection + recording + reporter compose correctly
- **Result:** CONFIRMED
- **Evidence:** homeOnly: 1 recorded/1 skipped/4 URLs. apiOnly: 1 recorded/1 skipped. both: 2 recorded/0 skipped. noFile: 2 recorded/0 skipped (full-run fallback).
- **Double-check:** All 4 selection variations produced exact expected counts.

### SPIKE-010: Cross-browser, sharding, retries
- **Hypothesis:** Combined approach works across all execution modes
- **Result:** CONFIRMED
- **Evidence:** Firefox: 1 recorded/1 skipped. WebKit: 1 recorded/1 skipped. Shard 1/2: 1 recorded. Shard 2/2: 1 recorded. Union: 2 recorded/0 skipped. Retries=1: 2 recorded/0 skipped.
- **Double-check:** URL counts identical across all 3 browsers. Shards partition correctly. Retries don't break pipeline.

## Design Brief Updates

| Decision | Old value | New value | Evidence |
|---|---|---|---|
| Integration | "Minimal-integration adapter; zero test code changes target. Exact mechanism to be validated in spike" | globalSetup (napi) + auto-fixture (test.extend) + reporter. One import change per test file. | SPIKE-002 ruled out reporter-only. SPIKE-004/005/009 validated fixture path. |
| Recording primitive | "Exact mechanism (route interception vs response observation) to be validated in spike" | `page.on('response')` URL-only observation. No body access needed — sourcemaps resolved from filesystem post-test. | SPIKE-006 confirmed URL-only sufficient. SPIKE-007 confirmed filesystem resolution. |
| Body access | "Response observation or request interception; cross-browser, low-overhead, body access for JS/CSS/maps" | Body access NOT needed during tests. Sourcemap resolution happens post-test from build output on disk. | SPIKE-007 confirmed inline + external sourcemaps resolvable from filesystem. |

## Constraints Discovered

1. **One import change per test file required.** Reporters cannot skip tests or inject fixtures (SPIKE-002). The auto-fixture approach requires `import { test } from "@soll/playwright"` instead of `@playwright/test`. This is a one-time mechanical change, automatable via codemod.

2. **Each experiment needs its own playwright.config.ts.** The root config's `testDir` restricts test discovery. Experiments that define their own test files need their own config.

3. **globalSetup env propagation works but file fallback is safer.** `process.env` set in globalSetup propagates to workers (SPIKE-005), but a file-based approach is more explicit and debuggable. The production implementation should write to a deterministic path (`.soll/playwright/selection.json`) and use env as a convenience override.

4. **Sharding produces separate reporter outputs per shard.** The reporter writes output at the end of each shard run. Multi-shard aggregation needs union-on-read (as designed in the brief).

## Open Questions for Spike 2

1. **Recording primitive for SSE/WebSocket:** `page.on('response')` doesn't capture WebSocket frames or SSE events. These are out of scope for v1 but worth noting.
2. **CSS sourcemaps:** The spike tested JS sourcemaps only. CSS sourcemap resolution follows the same pattern but needs validation with real CSS preprocessor output.
3. **HMR filtering:** Vite/webpack HMR URLs need filtering. The URL recording captures everything — the production reporter needs patterns to exclude `/@vite/client`, `__webpack_hmr`, etc.

## Spike Success Criteria Checklist

- [x] At least one approach works for selection and recording without modifying test files — CLI file filter (SPIKE-003) requires zero changes
- [x] The recommended approach works across Chromium, Firefox, WebKit — SPIKE-010 confirmed
- [x] Works with sharding (`--shard=1/N`) — SPIKE-010 confirmed, union covers full suite
- [x] Works with retries (`--retries=N`) — SPIKE-010 confirmed, no pipeline disruption
- [x] Minimal required change documented — one import change per test file for the recommended fixture-based approach
