/**
 * Spike 6: setupFiles version of the recorder.
 *
 * setupFiles run before the test framework (Jest globals) is injected.
 * This means:
 * - `expect` is NOT available
 * - `beforeAll`/`afterAll` are NOT available
 * - `diagnostics_channel` SHOULD work (it's a Node.js API)
 * - Test file path identification must use Jest environment variables or globals
 *
 * We test:
 * 1. Can we subscribe to diagnostics_channel here?
 * 2. What test file identification is available?
 * 3. What Jest-specific globals exist?
 */

import { subscribe } from "node:diagnostics_channel";
import { writeFileSync, mkdirSync } from "node:fs";
import path from "node:path";

interface RecordedRequest {
  method: string;
  path: string;
  origin: string;
  timestamp: number;
  source: "setupFiles";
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
      source: "setupFiles",
    });
  });
  channelSubscribed = true;
} catch (e) {
  channelSubscribed = false;
}

// Probe 2: Test file identification mechanisms
const probes = {
  // Jest environment variables
  JEST_WORKER_ID: process.env.JEST_WORKER_ID ?? null,

  // Check if expect is available (it shouldn't be in setupFiles)
  expectAvailable: typeof (globalThis as Record<string, unknown>).expect === "function",

  // Check for __filename (set by Jest's module system)
  __filename_value: typeof __filename !== "undefined" ? __filename : null,

  // Check for various Jest globals
  jestGlobalAvailable: typeof (globalThis as Record<string, unknown>).jest === "function",

  // process.env for test path
  TEST_FILE_env: process.env.TEST_FILE ?? null,

  // Check globalThis for jest-specific properties
  globalThisKeys: Object.keys(globalThis).filter(
    (k) =>
      k.toLowerCase().includes("jest") ||
      k.toLowerCase().includes("test") ||
      k.startsWith("__")
  ),

  channelSubscribed,
};

// Expose state globally for the test files and the afterFramework setup to read
(globalThis as Record<string, unknown>).__setupFilesProbes = probes;
(globalThis as Record<string, unknown>).__setupFilesRecordings = recordings;

// Register a process exit handler to write results (since we don't have afterAll)
process.on("beforeExit", () => {
  const outDir = path.join(__dirname, ".tmp");
  mkdirSync(outDir, { recursive: true });

  const outPath = path.join(outDir, `setupFiles-worker-${process.env.JEST_WORKER_ID ?? "unknown"}.json`);
  writeFileSync(
    outPath,
    JSON.stringify(
      {
        hook: "setupFiles",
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
});
