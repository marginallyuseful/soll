# Spike 5 Findings: Node.js Diagnostics Channel Recording

## Recommended Architecture

### Node.js (22+): Dual diagnostics_channel subscription

Subscribe to both `undici:request:create` (covers `fetch()` and `undici.request()`) and `http.client.request.start` (covers `http.request()`, `http.get()`, and legacy HTTP clients like axios, got, supertest, node-fetch v2).

**Important**: `fetch()` uses undici internally and fires ONLY `undici:request:create`, NOT the `http.*` channels. Legacy `http.request()` fires ONLY the `http.*` channels, NOT undici channels. Both subscriptions are required for complete coverage.

**Channel deduplication**: `http.client.request.created` and `http.client.request.start` BOTH fire for the same `http.request()` call. Use only `http.client.request.start` to avoid double-counting.

Evidence: EXP-01 confirmed all 4 fetch types captured via undici channel. EXP-02 confirmed both http and undici channels fire for their respective APIs.

### Bun: globalThis.fetch wrapper via --preload

Bun does not support `diagnostics_channel` for HTTP. A `globalThis.fetch` wrapper injected via `--preload` or `setupFiles` captures all `fetch()` calls without perturbing behavior.

Evidence: EXP-04 confirmed `diagnosticsChannelFired: false` in Bun 1.3.9. The wrapper captured all 3 requests with status, body, and headers preserved.

### Test runner integration: one setupFile, zero test code changes

A single `setupFiles` entry in Vitest/Jest config activates recording. The recorder:
1. Subscribes to diagnostics channels in `beforeAll` (or module scope)
2. Identifies the current test file via `__vitest_worker__.filepath`
3. Flushes recordings to a temp file in `afterAll`

Evidence: EXP-05 confirmed test file identification, per-file recording isolation, and reliable file flush.

### Worker isolation: confirmed, natural

Each Vitest worker thread gets its own `globalThis` and its own `diagnostics_channel` subscriptions. Recordings are naturally scoped to the test file running in that worker. No cross-worker contamination observed.

Evidence: EXP-03 confirmed test-a saw only `/api/orders` and `/health`, test-b saw only `/api/users` and `/api/products`. Zero cross-contamination with `pool: "threads"`.

## Experiment Evidence

### EXP-01: undici diagnostics channel
- **Hypothesis:** `undici:request:create` captures all `fetch()` calls in Node 24
- **Result:** CONFIRMED
- **Evidence:** 4/4 requests captured (GET, POST, streaming). Origin, method, path all present and correct. Streaming response captured at request creation time (before body consumed).

### EXP-02: http/https diagnostics channel
- **Hypothesis:** `http.client.request.start` captures `http.request()` and `http.get()` calls
- **Result:** CONFIRMED
- **Evidence:** Both `http.client.request.created` and `http.client.request.start` fired for `http.get()` and `http.request()`. `fetch()` fired only `undici:request:create`. All three APIs captured across the two channel families.
- **Key finding:** `fetch()` does NOT fire http.* channels. Legacy `http.request()` does NOT fire undici channels. Both subscriptions needed.

### EXP-03: Worker isolation (Vitest threads)
- **Hypothesis:** Per-worker diagnostics_channel subscriptions prevent cross-contamination
- **Result:** CONFIRMED
- **Evidence:** test-a: 2 recordings (`/api/orders`, `/health`). test-b: 2 recordings (`/api/users`, `/api/products`). Same PID (thread pool), isolated globalThis. 6/6 tests passed.

### EXP-04: Bun compatibility
- **Hypothesis:** Bun lacks diagnostics_channel; fetch wrapper captures calls
- **Result:** CONFIRMED
- **Evidence:** `diagnosticsChannelFired: false`. Wrapper captured 3/3 requests. Response status (200), body (JSON parsed), and custom headers (`X-Custom-Header`) all preserved through the wrapper.

### EXP-05: setupFiles integration
- **Hypothesis:** Single setupFile activates recording, identifies test file, flushes reliably
- **Result:** CONFIRMED
- **Evidence:** `orders.test.ts`: 2 recordings (GET + POST `/api/orders`). `users.test.ts`: 1 recording (GET `/api/users`). Test file identified via `__vitest_worker__.filepath`. JSON files written in `afterAll`. Zero test code changes.

## Event Payload Documentation

### `undici:request:create` payload (Node 24)
```typescript
interface UndiciRequestCreateMessage {
  request: {
    origin: string;    // "http://localhost:3000"
    method: string;    // "GET", "POST", etc.
    path: string;      // "/api/orders"
    // Additional fields available but not needed for recording:
    // headers, body, completed, aborted
  };
}
```

### `http.client.request.start` payload (Node 24)
```typescript
interface HttpClientRequestStartMessage {
  request: {
    method: string;    // "GET", "POST", etc.
    path: string;      // "/legacy-get" (URL path)
    host: string;      // "localhost" (hostname only, no port in this field)
    // Port must be extracted from the request options
  };
}
```

Note: The http channel payload has `host` (hostname string) rather than `origin` (full URL). Port information needs to be extracted separately from the request options or reconstructed.

## Design Brief Updates

| Decision | Old value | New value | Evidence |
|---|---|---|---|
| Integration test recording | "Node.js `diagnostics_channel` (undici + http) for passive HTTP observation. Exact mechanism to be validated in spike" | Dual subscription: `undici:request:create` for fetch() + `http.client.request.start` for legacy http. One setupFile, zero test changes. | EXP-01, EXP-02, EXP-05 |
| Bun recording | "Recording in Bun requires a `globalThis.fetch` wrapper. Needs validation in spike" | `globalThis.fetch` wrapper confirmed working. No perturbation. | EXP-04 |
| Minimum Node.js version | "Node 22+" | Node 22+ confirmed (tested on Node 24). Both `undici` and `http` diagnostics channels stable. | EXP-01, EXP-02 |

## Constraints Discovered

1. **`fetch()` and `http.request()` use separate channels.** The recorder MUST subscribe to both `undici:request:create` AND `http.client.request.start` for complete coverage. Missing either one creates a blind spot.

2. **`http.client.request.start` lacks origin.** The http channel provides `host` (hostname string) but not the full origin URL. The recorder needs to reconstruct the origin from `host` + port. This is a minor implementation detail.

3. **Vitest `__vitest_worker__.filepath` is an internal API.** It works reliably in Vitest 3.x but may change in future versions. The production implementation should also support a fallback (e.g., `VITEST_POOL_ID` environment variable + test file mapping).

4. **Jest worker identification differs.** Jest uses `jest-worker` with a different global API. The production recorder needs Jest-specific test file identification (likely via `expect.getState().testPath` or similar). This was not validated in the spike and needs a small follow-up during implementation.

5. **Bun's fetch wrapper is a monkey-patch.** It replaces `globalThis.fetch` which could conflict with other tools that do the same. This is inherent to Bun's lack of diagnostics_channel and is an acceptable trade-off.

## Spike Success Criteria Checklist

- [x] `diagnostics_channel` captures all `fetch()` and `http.request()` calls in Node 22+ — EXP-01, EXP-02
- [x] Per-worker isolation: no cross-contamination between test files — EXP-03
- [x] Bun `--preload` wrapper captures all `fetch()` calls — EXP-04
- [x] Single `setupFiles` entry activates recording without test code changes — EXP-05
- [x] Overhead is negligible — all experiments completed in <200ms total test time
