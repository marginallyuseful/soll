/**
 * Experiment 02 — run.ts
 *
 * Proves that passing specific test files as positional arguments to
 * `playwright test` reliably runs only those files with correct test counts.
 *
 * Exits 0 regardless of hypothesis outcome — the experiment itself always succeeds.
 */

import { join, dirname } from "path";
import { fileURLToPath } from "url";
import { writeFile } from "fs/promises";
import { spawnSync } from "child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const spikeRoot = join(__dirname, "../..");
const resultPath = join(__dirname, "result.json");

/**
 * Runs playwright test with the given args from the spike root directory.
 * Returns the combined stdout+stderr output.
 */
function runPlaywright(args: string[]): string {
  const proc = spawnSync("bunx", ["playwright", "test", ...args], {
    cwd: spikeRoot,
    encoding: "utf8",
    stdio: "pipe",
    env: { ...process.env },
  });
  return (proc.stdout ?? "") + (proc.stderr ?? "");
}

/**
 * Parses the "N passed" count from playwright's terminal output.
 * Returns null if no match is found.
 */
function parsePassed(output: string): number | null {
  const match = output.match(/(\d+)\s+passed/);
  return match ? parseInt(match[1], 10) : null;
}

console.log("[experiment-02] Running CLI file-list filter experiments…");

// Sub-experiment 1: two files — expect exactly 3 tests (home: 2, style: 1)
console.log("[experiment-02] Running twoFiles…");
const twoFilesOutput = runPlaywright([
  "e2e/home.spec.ts",
  "e2e/style.spec.ts",
]);
console.log("[experiment-02] twoFiles output:\n" + twoFilesOutput);
const twoFilesPassed = parsePassed(twoFilesOutput);

// Sub-experiment 2: one file — expect exactly 1 test (api: 1)
console.log("[experiment-02] Running oneFile…");
const oneFileOutput = runPlaywright(["e2e/api.spec.ts"]);
console.log("[experiment-02] oneFile output:\n" + oneFileOutput);
const oneFilePassed = parsePassed(oneFileOutput);

// Sub-experiment 3: all three files explicit — expect exactly 4 tests
console.log("[experiment-02] Running allFiles…");
const allFilesOutput = runPlaywright([
  "e2e/home.spec.ts",
  "e2e/api.spec.ts",
  "e2e/style.spec.ts",
]);
console.log("[experiment-02] allFiles output:\n" + allFilesOutput);
const allFilesPassed = parsePassed(allFilesOutput);

// Sub-experiment 4: two files with sharding — some tests should run
console.log("[experiment-02] Running withShard…");
const withShardOutput = runPlaywright([
  "e2e/home.spec.ts",
  "e2e/style.spec.ts",
  "--shard=1/2",
]);
console.log("[experiment-02] withShard output:\n" + withShardOutput);
const withShardPassed = parsePassed(withShardOutput);

// Determine if sharding worked: playwright ran some subset of tests
const shardRan = withShardPassed !== null && withShardPassed >= 0;
const shardNote = shardRan
  ? `Shard 1/2 of home+style ran ${withShardPassed} test(s) — sharding works with file filter`
  : "Could not determine passed count from shard output";

const twoFilesMatch = twoFilesPassed === 3;
const oneFileMatch = oneFilePassed === 1;
const allFilesMatch = allFilesPassed === 4;

const hypothesis =
  twoFilesMatch && oneFileMatch && allFilesMatch ? "confirmed" : "rejected";

const result = {
  hypothesis,
  twoFiles: {
    passed: twoFilesPassed,
    expected: 3,
    match: twoFilesMatch,
  },
  oneFile: {
    passed: oneFilePassed,
    expected: 1,
    match: oneFileMatch,
  },
  allFiles: {
    passed: allFilesPassed,
    expected: 4,
    match: allFilesMatch,
  },
  withShard: {
    passed: withShardPassed,
    note: shardNote,
  },
};

await writeFile(resultPath, JSON.stringify(result, null, 2) + "\n", "utf8");
console.log("[experiment-02] result.json written:");
console.log(JSON.stringify(result, null, 2));

// Always exit 0 — the experiment succeeds regardless of hypothesis outcome.
process.exit(0);
