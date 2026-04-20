# Spike 2 Findings: Recording Primitive Selection

## Status: Resolved by Spike 1

Spike 1 experiments conclusively answered all Spike 2 questions. No additional experimentation needed.

## Answers to Spike 2 Questions

### 1. `page.on('response')` / `context.on('response')`

**Can `response.body()` reliably access JS/CSS response bodies?**
Not needed. Spike 1 (SPIKE-007) proved sourcemaps are resolvable from the filesystem post-test. The recording primitive only needs to capture URLs, not response bodies.

**Does it work across all three browser engines?**
Yes. SPIKE-010 confirmed identical URL capture in Chromium, Firefox, and WebKit.

**Can it observe all request types?**
Yes. SPIKE-006 confirmed document, script, stylesheet, and fetch/XHR all captured.

### 2. `page.route()` with passthrough

**Not recommended.** Since `page.on('response')` provides everything needed (URL recording) without perturbation, there is no reason to use `page.route()` which risks caching/streaming/SSE side effects.

### 3. Hybrid approach

**Not needed.** Pure `page.on('response')` observation is sufficient. Body access is not required during test execution.

## Decision

| Aspect | Choice | Evidence |
|---|---|---|
| Recording primitive | `page.on('response')` URL-only observation | SPIKE-006, SPIKE-010 |
| Body access | Not needed during tests | SPIKE-007 (filesystem resolution) |
| Sourcemap resolution | Post-test, from build output on disk | SPIKE-007 |
| Cross-browser | Confirmed (Chromium, Firefox, WebKit) | SPIKE-010 |
| Behavioral impact | Zero perturbation | SPIKE-006 |

## Remaining edge cases (deferred to implementation)

1. **CSS sourcemaps:** Same filesystem resolution pattern as JS. Needs validation with real preprocessor output during implementation.
2. **SSE/WebSocket:** Not captured by `page.on('response')`. Out of scope for v1.
3. **HMR URL filtering:** Production reporter needs configurable patterns to exclude `/@vite/client`, `__webpack_hmr`, etc.
