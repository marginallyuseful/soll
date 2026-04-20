/**
 * Spike 6: setupFilesAfterFramework version of the recorder.
 *
 * setupFilesAfterFramework runs AFTER the test framework (Jest globals) is injected.
 * This means:
 * - `expect` IS available
 * - `beforeAll`/`afterAll` ARE available
 * - `expect.getState().testPath` should give us the current test file
 * - `diagnostics_channel` SHOULD work
 *
 * We test:
 * 1. Does `expect.getState().testPath` provide the test file path?
 * 2. Can we subscribe to diagnostics_channel here too?
 * 3. Does afterAll fire reliably for flushing?
 */

import { subscribe } from "node:diagnostics_channel";
import { writeFileSync, mkdirSync } from "node:fs";
import path from "node:path";

interface RecordedRequest {
  method: string;
  path: string;
  origin: string;
  timestamp: number;
  source: "setupFilesAfterFramework";
}

const recordings: RecordedRequest[] = [];

// Probe 1: diagnostics_channel subscription
let channelSubscribed = false;
try {
  subscribe("undici:request:create", (message: unknown) => {
    const msg = message as {
      request: { origin: string; method: string; path: string };
    };
    recordings.push({
      method: msg.request.method,
      path: msg.request.path,
      origin: msg.request.origin,
      timestamp: Date.now(),
      source: "setupFilesAfterFramework",
    });
  });
  channelSubscribed = true;
} catch (e) {
  channelSubscribed = false;
}

// Probe 2: Test file identification via expect.getState()
let testPathFromExpect: string | null = null;
let expectGetStateAvailable = false;
try {
  const state = (expect as any).getState();
  expectGetStateAvailable = true;
  testPathFromExpect = state?.testPath ?? null;
} catch (e) {
  // expect might not be available or getState might not exist
}

// Probe 3: Other identification mechanisms
const probes = {
  testPathFromExpect,
  expectGetStateAvailable,
  JEST_WORKER_ID: process.env.JEST_WORKER_ID ?? null,
  __filename_value: typeof __filename !== "undefined" ? __filename : null,
  channelSubscribed,
  // Check what expect.getState() returns
  expectStateKeys: (() => {
    try {
      return Object.keys((expect as any).getState());
    } catch {
      return [];
    }
  })(),
};

// Expose state globally
(globalThis as Record<string, unknown>).__afterFrameworkProbes = probes;
(globalThis as Record<string, unknown>).__afterFrameworkRecordings = recordings;

// Use afterAll to flush recordings (available in this hook)
afterAll(() => {
  // Re-read testPath from expect.getState() — it may have been set after setup
  let currentTestPath: string | null = null;
  try {
    currentTestPath = (expect as any).getState()?.testPath ?? null;
  } catch {
    // fallback
  }

  const outDir = path.join(__dirname, ".tmp");
  mkdirSync(outDir, { recursive: true });

  const safeName = currentTestPath
    ? path.basename(currentTestPath).replace(/\.[^.]+$/, "")
    : `worker-${process.env.JEST_WORKER_ID ?? "unknown"}`;

  const outPath = path.join(outDir, `afterFramework-${safeName}.json`);
  writeFileSync(
    outPath,
    JSON.stringify(
      {
        hook: "setupFilesAfterFramework",
        testPath: currentTestPath,
        probes,
        recordingCount: recordings.length,
        recordings: recordings.map((r) => ({
          method: r.method,
          path: r.path,
          origin: r.origin,
        })),
      },
      null,
      2
    )
  );
  console.log(`SOLL_AFTER_FRAMEWORK_WRITTEN=${outPath}`);
});
