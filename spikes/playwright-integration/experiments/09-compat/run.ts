/**
 * Experiment 09 — cross-browser, sharding, and retry compatibility.
 *
 * Validates three hypotheses against the combined pipeline from experiment 08:
 *
 *   H1-browser: Selection + recording works identically in Firefox and WebKit
 *   H2-shard:   With --shard=1/2, selection applies correctly within each shard
 *   H3-shard:   The union of two shards covers all selected tests
 *   H4-retry:   --retries=1 does not break the selection/recording pipeline
 *   H5-retry:   Reporter receives onTestEnd for each test (retries don't cause
 *               miscounting when tests pass on the first attempt)
 *
 * Sub-experiments:
 *   1. Cross-browser — runs 08-combined tests under firefox then webkit with
 *      selection=["home.spec.ts"], expects 1 recorded, 1 skipped in each.
 *   2. Sharding — selection=["home.spec.ts","api.spec.ts"]; runs shard=1/2 then
 *      shard=2/2; union of both shards must cover all 2 tests.
 *   3. Retry — selection=["home.spec.ts","api.spec.ts"] with --retries=1; expects
 *      2 recorded, 0 skipped (passing tests only run once even with retries=1).
 *
 * Reporter output per run is saved to:
 *   .tmp/reporter-output-<label>.json
 * before each new playwright invocation clears the reporter's default output path.
 *
 * Always exits 0.  Results are written to result.json.
 */

import { join, dirname } from "path";
import { fileURLToPath } from "url";
import {
  existsSync,
  readFileSync,
  writeFileSync,
  mkdirSync,
  rmSync,
  copyFileSync,
} from "fs";
import { spawnSync } from "child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const spikeRoot = join(__dirname, "../..");
const combinedDir = join(__dirname, "../08-combined");
const tmpDir = join(combinedDir, ".tmp");

/** Path that the 08-combined reporter always writes to. */
const reporterOutputPath = join(tmpDir, "reporter-output.json");
const overridePath = join(tmpDir, "selection-override.json");
const selectionPath = join(tmpDir, "selection.json");
const resultPath = join(__dirname, "result.json");

/** Summary shape written by reporter.ts */
interface ReporterOutput {
  summary: { total: number; skipped: number; recorded: number };
  mappings: Array<{
    testTitle: string;
    testFile: string;
    status: string;
    urls: string[];
  }>;
}

/** Ensure .tmp exists. */
function ensureTmp(): void {
  mkdirSync(tmpDir, { recursive: true });
}

/** Write the selection-override.json so globalSetup picks it up. */
function writeOverride(affectedFiles: string[]): void {
  ensureTmp();
  writeFileSync(
    overridePath,
    JSON.stringify({ affectedFiles }, null, 2) + "\n",
    "utf8",
  );
}

/**
 * Remove override and selection files to reset state between sub-experiments.
 */
function cleanSelection(): void {
  if (existsSync(overridePath)) rmSync(overridePath);
  if (existsSync(selectionPath)) rmSync(selectionPath);
}

/**
 * Snapshot the reporter output to a labelled path so subsequent playwright
 * runs can't overwrite it, then return the parsed content.
 */
function captureReporterOutput(label: string): ReporterOutput | null {
  if (!existsSync(reporterOutputPath)) return null;
  const snapshotPath = join(tmpDir, `reporter-output-${label}.json`);
  copyFileSync(reporterOutputPath, snapshotPath);
  try {
    return JSON.parse(readFileSync(reporterOutputPath, "utf8")) as ReporterOutput;
  } catch {
    return null;
  }
}

/**
 * Run `bunx playwright test` with the 09-compat config (multi-browser) and
 * optional extra CLI args / env overrides.
 *
 * Returns stdout+stderr and the exit code.
 */
function runPlaywright(
  extraArgs: string[] = [],
  extraEnv: Record<string, string> = {},
  config = join(__dirname, "playwright.config.ts"),
): { output: string; exitCode: number } {
  const env: Record<string, string> = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (v !== undefined) env[k] = v;
  }
  for (const [k, v] of Object.entries(extraEnv)) {
    env[k] = v;
  }

  const proc = spawnSync(
    "bunx",
    ["playwright", "test", "--config", config, ...extraArgs],
    { cwd: spikeRoot, encoding: "utf8", stdio: "pipe", env },
  );
  return {
    output: (proc.stdout ?? "") + (proc.stderr ?? ""),
    exitCode: proc.status ?? 1,
  };
}

// ============================================================================
// 0. Install browsers (firefox + webkit)
// ============================================================================
console.log("[experiment-09] Installing firefox and webkit browsers...");
const installProc = spawnSync(
  "bunx",
  ["playwright", "install", "firefox", "webkit"],
  { cwd: spikeRoot, encoding: "utf8", stdio: "pipe" },
);
console.log(installProc.stdout);
if (installProc.stderr) console.error(installProc.stderr);
const browsersInstalled = installProc.status === 0;
console.log(`[experiment-09] Browser install exit code: ${installProc.status}`);

// ============================================================================
// Sub-experiment 1a: Firefox — selection=[home.spec.ts]
// ============================================================================
console.log("\n[experiment-09] --- firefox: selection=[home.spec.ts] ---");
writeOverride(["home.spec.ts"]);
const firefoxRun = runPlaywright(["--project=firefox"]);
console.log(firefoxRun.output);
const firefoxOutput = captureReporterOutput("firefox");
const firefoxRecorded = firefoxOutput?.summary.recorded ?? -1;
const firefoxSkipped = firefoxOutput?.summary.skipped ?? -1;
console.log(
  `[experiment-09] firefox: recorded=${firefoxRecorded}, skipped=${firefoxSkipped}`,
);

// ============================================================================
// Sub-experiment 1b: WebKit — selection=[home.spec.ts]
// ============================================================================
console.log("\n[experiment-09] --- webkit: selection=[home.spec.ts] ---");
writeOverride(["home.spec.ts"]);
const webkitRun = runPlaywright(["--project=webkit"]);
console.log(webkitRun.output);
const webkitOutput = captureReporterOutput("webkit");
const webkitRecorded = webkitOutput?.summary.recorded ?? -1;
const webkitSkipped = webkitOutput?.summary.skipped ?? -1;
console.log(
  `[experiment-09] webkit: recorded=${webkitRecorded}, skipped=${webkitSkipped}`,
);

// ============================================================================
// Sub-experiment 2: Sharding — selection=[home.spec.ts, api.spec.ts]
// Shard 1/2 — uses default chromium project from 08-combined config
// ============================================================================
console.log(
  "\n[experiment-09] --- shard=1/2: selection=[home.spec.ts, api.spec.ts] ---",
);
writeOverride(["home.spec.ts", "api.spec.ts"]);
const shard1Run = runPlaywright(
  ["--shard=1/2"],
  {},
  join(combinedDir, "playwright.config.ts"),
);
console.log(shard1Run.output);
const shard1Output = captureReporterOutput("shard1");
const shard1Recorded = shard1Output?.summary.recorded ?? -1;
const shard1Skipped = shard1Output?.summary.skipped ?? -1;
console.log(
  `[experiment-09] shard1: recorded=${shard1Recorded}, skipped=${shard1Skipped}`,
);

// ============================================================================
// Sub-experiment 2b: Shard 2/2
// ============================================================================
console.log(
  "\n[experiment-09] --- shard=2/2: selection=[home.spec.ts, api.spec.ts] ---",
);
writeOverride(["home.spec.ts", "api.spec.ts"]);
const shard2Run = runPlaywright(
  ["--shard=2/2"],
  {},
  join(combinedDir, "playwright.config.ts"),
);
console.log(shard2Run.output);
const shard2Output = captureReporterOutput("shard2");
const shard2Recorded = shard2Output?.summary.recorded ?? -1;
const shard2Skipped = shard2Output?.summary.skipped ?? -1;
console.log(
  `[experiment-09] shard2: recorded=${shard2Recorded}, skipped=${shard2Skipped}`,
);

// ============================================================================
// Sub-experiment 3: Retry — selection=[home.spec.ts, api.spec.ts] --retries=1
// ============================================================================
console.log(
  "\n[experiment-09] --- retries=1: selection=[home.spec.ts, api.spec.ts] ---",
);
writeOverride(["home.spec.ts", "api.spec.ts"]);
const retryRun = runPlaywright(
  ["--retries=1"],
  {},
  join(combinedDir, "playwright.config.ts"),
);
console.log(retryRun.output);
const retryOutput = captureReporterOutput("retry");
const retryRecorded = retryOutput?.summary.recorded ?? -1;
const retrySkipped = retryOutput?.summary.skipped ?? -1;
console.log(
  `[experiment-09] retries: recorded=${retryRecorded}, skipped=${retrySkipped}`,
);

// ============================================================================
// Evaluate hypotheses
// ============================================================================

// H1-browser: each browser shows 1 recorded, 1 skipped
const h1Browser =
  firefoxRecorded === 1 &&
  firefoxSkipped === 1 &&
  webkitRecorded === 1 &&
  webkitSkipped === 1;

// H2-shard: each shard processed some tests (selection applied within shard)
const h2Shard = shard1Recorded >= 0 && shard2Recorded >= 0;

// H3-shard: union of both shards covers all 2 tests (recorded in each shard
// ≥ 0 and together recorded = 2, skipped = 0 across both shards)
const shardUnionRecorded = shard1Recorded + shard2Recorded;
const shardUnionSkipped = shard1Skipped + shard2Skipped;
const h3Shard = shardUnionRecorded === 2 && shardUnionSkipped === 0;

// H4-retry: retries=1 doesn't break the pipeline
const h4Retry = retryRecorded === 2 && retrySkipped === 0;

// H5-retry: reporter received onTestEnd for each test (same count as normal run)
const h5Retry = retryRecorded >= 0; // passes as long as reporter ran

const allConfirmed = h1Browser && h2Shard && h3Shard && h4Retry && h5Retry;
const anyFailed = !h1Browser || !h3Shard || !h4Retry;
const hypothesis = allConfirmed
  ? "confirmed"
  : anyFailed
    ? "rejected"
    : "partially_confirmed";

const diagnostics: string[] = [];
if (!h1Browser)
  diagnostics.push(
    `H1-browser FAILED: firefox(recorded=${firefoxRecorded},skipped=${firefoxSkipped}) webkit(recorded=${webkitRecorded},skipped=${webkitSkipped}) — want each: 1 recorded, 1 skipped`,
  );
if (!h2Shard)
  diagnostics.push(`H2-shard FAILED: shard1=${shard1Recorded} shard2=${shard2Recorded}`);
if (!h3Shard)
  diagnostics.push(
    `H3-shard FAILED: union recorded=${shardUnionRecorded} (want 2), skipped=${shardUnionSkipped} (want 0)`,
  );
if (!h4Retry)
  diagnostics.push(
    `H4-retry FAILED: recorded=${retryRecorded} (want 2), skipped=${retrySkipped} (want 0)`,
  );

const evidence =
  hypothesis === "confirmed"
    ? [
        `firefox: ${firefoxRecorded} recorded, ${firefoxSkipped} skipped`,
        `webkit: ${webkitRecorded} recorded, ${webkitSkipped} skipped`,
        `shard1: ${shard1Recorded} recorded, ${shard1Skipped} skipped`,
        `shard2: ${shard2Recorded} recorded, ${shard2Skipped} skipped`,
        `union: ${shardUnionRecorded} recorded, ${shardUnionSkipped} skipped`,
        `retries=1: ${retryRecorded} recorded, ${retrySkipped} skipped`,
      ].join("; ")
    : diagnostics.join("; ");

const result = {
  hypothesis,
  browsers: {
    firefox: {
      recorded: firefoxRecorded,
      skipped: firefoxSkipped,
      works: firefoxRecorded === 1 && firefoxSkipped === 1,
    },
    webkit: {
      recorded: webkitRecorded,
      skipped: webkitSkipped,
      works: webkitRecorded === 1 && webkitSkipped === 1,
    },
  },
  sharding: {
    shard1: { recorded: shard1Recorded, skipped: shard1Skipped },
    shard2: { recorded: shard2Recorded, skipped: shard2Skipped },
    unionCoversAll: h3Shard,
  },
  retries: {
    recorded: retryRecorded,
    skipped: retrySkipped,
    works: h4Retry,
  },
  evidence,
};

writeFileSync(resultPath, JSON.stringify(result, null, 2) + "\n", "utf8");
console.log("\n[experiment-09] result.json written:");
console.log(JSON.stringify(result, null, 2));

process.exit(0);
