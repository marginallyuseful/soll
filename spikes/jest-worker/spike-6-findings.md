# Spike 6 Findings: Jest Worker Identification

## Recommended Architecture

### Test file identification: `expect.getState().testPath` via `setupFilesAfterEnv`

Use `setupFilesAfterEnv` (not `setupFilesAfterFramework` -- that name does not exist in Jest). This hook runs after Jest injects `expect`, `beforeAll`, `afterAll`, etc., but before each test file executes.

At module evaluation time in `setupFilesAfterEnv`, `expect.getState().testPath` returns the absolute path to the current test file (e.g., `/abs/path/to/test-a.test.ts`). This is the primary mechanism for identifying which test file is being recorded.

Evidence: All three configurations confirmed `testPath` is available and correct. `setupFiles` does NOT have `expect` -- it runs before the framework is injected.

### Per-worker isolation: confirmed, natural

Jest re-evaluates `setupFiles` and `setupFilesAfterEnv` modules for each test file, even when the same worker runs multiple files sequentially. This means:

1. `diagnostics_channel` subscriptions created in setup files are scoped to a single test file execution
2. Module-level variables (like a `recordings` array) are fresh for each test file
3. No cross-worker and no cross-file contamination occurs

Evidence: In the `both hooks` config, both test files ran on `JEST_WORKER_ID: "1"` (same worker, sequential). Despite this, test-a recorded only `/api/orders` and `/health`, while test-b recorded only `/api/users`. Zero cross-contamination.

### `setupFiles` vs `setupFilesAfterEnv`

| Capability | `setupFiles` | `setupFilesAfterEnv` |
|---|---|---|
| `diagnostics_channel` subscription | Yes | Yes |
| `expect.getState().testPath` | No (`expect` not injected yet) | Yes |
| `beforeAll` / `afterAll` | No | Yes |
| `jest.fn()` and other Jest globals | No | Yes |
| `__filename` | Points to setup file itself | Points to setup file itself |
| `JEST_WORKER_ID` | Available | Available |

**Conclusion:** `setupFilesAfterEnv` alone is sufficient. It can subscribe to `diagnostics_channel`, identify the test file, and flush recordings in `afterAll`. There is no need to split between `setupFiles` and `setupFilesAfterEnv`.

## Experiment Evidence

### Config 1: Both hooks (`jest.config.js`)
- **Result:** 11/11 tests passed
- **Key finding:** Both hooks can subscribe to `diagnostics_channel`. `setupFilesAfterEnv` provides `expect.getState().testPath`. Both ran on same worker (ID 1) with no cross-file contamination.

### Config 2: `setupFiles` only (`jest.config.setup-only.js`)
- **Result:** 11/11 tests passed
- **Key finding:** `setupFiles` can subscribe to `diagnostics_channel` but cannot identify the test file (no `expect`, no framework globals). `JEST_WORKER_ID` is available but identifies the worker, not the test file.

### Config 3: `setupFilesAfterEnv` only (`jest.config.after-only.js`)
- **Result:** 11/11 tests passed
- **Key finding:** `setupFilesAfterEnv` alone provides everything needed: `diagnostics_channel` subscription, `expect.getState().testPath`, and `afterAll` for flushing. This is the recommended single-hook approach.

## `expect.getState()` Fields

The following keys are available on `expect.getState()` in Jest 29:

```
assertionCalls, expectedAssertionsNumber, isExpectingAssertions,
numPassingAsserts, suppressedErrors, expand, snapshotState,
testPath, currentTestName
```

- `testPath`: absolute path to the current test file (the key field for soll)
- `currentTestName`: name of the currently running test (e.g., `"test-a: fetch recording and identification > fetches /api/orders"`)

## Design Brief Updates

| Decision | Old value | New value | Evidence |
|---|---|---|---|
| Jest test file identification | "likely via `expect.getState().testPath` or similar — needs validation" (spike-5, constraint #4) | `expect.getState().testPath` in `setupFilesAfterEnv` confirmed. Returns absolute path. | All 3 configs |
| Jest setup hook | Unknown | `setupFilesAfterEnv` (not `setupFilesAfterFramework`). Single hook sufficient for subscription + identification + flush. | Config 3 |
| Jest worker isolation | Unvalidated | Confirmed. Jest re-evaluates setup modules per test file. Same-worker sequential execution is isolated. | Config 1 (both files on worker 1, zero contamination) |

## Constraints Discovered

1. **Jest config key is `setupFilesAfterEnv`**, not `setupFilesAfterFramework`. Using the wrong name silently falls back to no-op with a validation warning.

2. **`JEST_WORKER_ID` identifies the worker, not the test file.** Multiple test files can run sequentially on the same worker. The worker ID is not useful for test file identification.

3. **`__filename` in setup files points to the setup file itself.** It does not reflect the test file being executed.

4. **`expect.getState().testPath` is available at module scope in `setupFilesAfterEnv`.** No need to defer to `beforeAll` -- it's set before the setup module evaluates. However, `currentTestName` is only populated inside running tests, not at module scope.

5. **Jest's `--forceExit` is needed** when test files start HTTP servers. Without it, Jest hangs waiting for open handles (the `beforeExit` handler in `setupFiles` may also delay exit).

## Spike Success Criteria Checklist

- [x] `expect.getState().testPath` provides the current test file path in `setupFilesAfterEnv`
- [x] `diagnostics_channel` subscriptions in `setupFiles` work (channel subscription is a Node.js API, independent of Jest)
- [x] `diagnostics_channel` subscriptions in `setupFilesAfterEnv` also work
- [x] Per-worker isolation confirmed: no cross-worker request contamination with `--maxWorkers=2`
- [x] Same-worker sequential isolation confirmed: Jest re-evaluates setup modules per test file
- [x] `setupFilesAfterEnv` alone is sufficient (no need for `setupFiles`)
