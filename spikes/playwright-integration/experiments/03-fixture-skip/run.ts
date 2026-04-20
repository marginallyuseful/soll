/**
 * Experiment 03 — run.ts
 *
 * Proves that a `test.extend()` auto-fixture reading an affected-file list
 * from disk can call `testInfo.skip()` to prevent execution of non-affected
 * tests.
 *
 * Three sub-experiments:
 *   inAffectedList    — home.spec.ts IS in the list → 2 passed, 0 skipped
 *   notInAffectedList — home.spec.ts is NOT in the list → 0 passed, 2 skipped
 *   noAffectedFile    — no file on disk → 2 passed, 0 skipped (fallback)
 *
 * Exits 0 regardless of hypothesis outcome — the experiment itself always succeeds.
 */

import { join, dirname } from "path";
import { fileURLToPath } from "url";
import { writeFile, unlink } from "fs/promises";
import { existsSync } from "fs";
import { spawnSync } from "child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const spikeRoot = join(__dirname, "../..");
const resultPath = join(__dirname, "result.json");
const AFFECTED_FILE = "/tmp/soll-spike-affected.json";

/**
 * Runs playwright test for `home.spec.ts` in experiment 03 from the spike
 * root directory.  Returns the combined stdout+stderr output.
 *
 * Uses the experiment-local `playwright.config.ts` which sets `testDir` to
 * the experiment directory so that `home.spec.ts` is discoverable, while
 * still starting the dev server via `webServer`.
 */
function runPlaywright(): string {
  const proc = spawnSync(
    "bunx",
    ["playwright", "test", "home.spec.ts", "--config", join(__dirname, "playwright.config.ts")],
    {
      cwd: spikeRoot,
      encoding: "utf8",
      stdio: "pipe",
      env: { ...process.env },
    },
  );
  return (proc.stdout ?? "") + (proc.stderr ?? "");
}

/**
 * Parses the "N passed" count from playwright's terminal output.
 * Returns 0 if no match is found (no passing tests).
 */
function parsePassed(output: string): number {
  const match = output.match(/(\d+)\s+passed/);
  return match ? parseInt(match[1], 10) : 0;
}

/**
 * Parses the "N skipped" count from playwright's terminal output.
 * Returns 0 if no match is found (no skipped tests).
 */
function parseSkipped(output: string): number {
  const match = output.match(/(\d+)\s+skipped/);
  return match ? parseInt(match[1], 10) : 0;
}

async function cleanup(): Promise<void> {
  if (existsSync(AFFECTED_FILE)) {
    await unlink(AFFECTED_FILE);
  }
}

console.log("[experiment-03] Running auto-fixture skip experiments…");

try {
  // Sub-experiment 1: home.spec.ts IS in the affected list → expect 2 passed, 0 skipped
  console.log("[experiment-03] Running inAffectedList…");
  await writeFile(AFFECTED_FILE, JSON.stringify({ affected: ["home.spec.ts"] }), "utf-8");
  const inAffectedOutput = runPlaywright();
  console.log("[experiment-03] inAffectedList output:\n" + inAffectedOutput);
  const inAffectedPassed = parsePassed(inAffectedOutput);
  const inAffectedSkipped = parseSkipped(inAffectedOutput);

  // Sub-experiment 2: home.spec.ts is NOT in the affected list → expect 0 passed, 2 skipped
  console.log("[experiment-03] Running notInAffectedList…");
  await writeFile(AFFECTED_FILE, JSON.stringify({ affected: ["other.spec.ts"] }), "utf-8");
  const notInAffectedOutput = runPlaywright();
  console.log("[experiment-03] notInAffectedList output:\n" + notInAffectedOutput);
  const notInAffectedPassed = parsePassed(notInAffectedOutput);
  const notInAffectedSkipped = parseSkipped(notInAffectedOutput);

  // Sub-experiment 3: no affected file → expect 2 passed, 0 skipped (graceful fallback)
  console.log("[experiment-03] Running noAffectedFile…");
  await cleanup();
  const noFileOutput = runPlaywright();
  console.log("[experiment-03] noAffectedFile output:\n" + noFileOutput);
  const noFilePassed = parsePassed(noFileOutput);
  const noFileSkipped = parseSkipped(noFileOutput);

  const hypothesis =
    inAffectedPassed === 2 &&
    inAffectedSkipped === 0 &&
    notInAffectedPassed === 0 &&
    notInAffectedSkipped === 2 &&
    noFilePassed === 2 &&
    noFileSkipped === 0
      ? "confirmed"
      : "rejected";

  const result = {
    hypothesis,
    inAffectedList: {
      passed: inAffectedPassed,
      skipped: inAffectedSkipped,
      expected: "2 passed, 0 skipped",
    },
    notInAffectedList: {
      passed: notInAffectedPassed,
      skipped: notInAffectedSkipped,
      expected: "0 passed, 2 skipped",
    },
    noAffectedFile: {
      passed: noFilePassed,
      skipped: noFileSkipped,
      expected: "2 passed, 0 skipped",
    },
  };

  await writeFile(resultPath, JSON.stringify(result, null, 2) + "\n", "utf8");
  console.log("[experiment-03] result.json written:");
  console.log(JSON.stringify(result, null, 2));
} finally {
  await cleanup();
}

// Always exit 0 — the experiment succeeds regardless of hypothesis outcome.
process.exit(0);
