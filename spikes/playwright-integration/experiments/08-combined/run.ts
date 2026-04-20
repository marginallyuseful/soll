/**
 * Experiment 08 — run.ts
 *
 * Validates the combined selection + recording + reporter pipeline across four
 * sub-experiments that cover every combination of affected file selection:
 *
 *   homeOnly  — ["home.spec.ts"]          → 1 recorded (home), 1 skipped (api)
 *   apiOnly   — ["api.spec.ts"]           → 1 skipped (home), 1 recorded (api)
 *   both      — ["home.spec.ts", "api.spec.ts"] → 0 skipped, 2 recorded
 *   noFile    — no selection file         → 0 skipped, 2 recorded (full-run fallback)
 *
 * For each sub-experiment:
 *   1. Write (or remove) the selection-override.json file in .tmp/.
 *   2. Run playwright — globalSetup reads the override and writes selection.json.
 *   3. Read .tmp/reporter-output.json written by the custom reporter.
 *   4. Verify counts and URL presence.
 *
 * Always exits 0.  Hypothesis outcome is written to result.json.
 */

import { join, dirname } from "path";
import { fileURLToPath } from "url";
import { existsSync, readFileSync, writeFileSync, mkdirSync, rmSync } from "fs";
import { spawnSync } from "child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const spikeRoot = join(__dirname, "../..");
const tmpDir = join(__dirname, ".tmp");
const overridePath = join(tmpDir, "selection-override.json");
const selectionPath = join(tmpDir, "selection.json");
const reporterOutputPath = join(tmpDir, "reporter-output.json");
const resultPath = join(__dirname, "result.json");

/** Summary shape written by reporter.ts */
interface ReporterOutput {
  summary: { total: number; skipped: number; recorded: number };
  mappings: Array<{ testTitle: string; testFile: string; status: string; urls: string[] }>;
}

/** Ensure .tmp exists. */
function ensureTmp(): void {
  mkdirSync(tmpDir, { recursive: true });
}

/** Write the selection-override.json so globalSetup picks it up. */
function writeOverride(affectedFiles: string[]): void {
  ensureTmp();
  writeFileSync(overridePath, JSON.stringify({ affectedFiles }, null, 2) + "\n", "utf8");
}

/**
 * Remove override and selection files so globalSetup falls back to its
 * default behaviour (or, for noFile, so the fixture gets no selection at all).
 */
function cleanSelection(): void {
  if (existsSync(overridePath)) rmSync(overridePath);
  if (existsSync(selectionPath)) rmSync(selectionPath);
}

/** Runs `bunx playwright test` with this experiment's config. */
function runPlaywright(
  extraEnv: Record<string, string> = {},
  config = join(__dirname, "playwright.config.ts"),
): {
  output: string;
  exitCode: number;
} {
  // Build a clean env: start from process.env, apply overrides, and strip any
  // keys explicitly set to undefined (used to unset SOLL_SELECTION_PATH).
  const env: Record<string, string> = {};
  for (const [k, v] of Object.entries(process.env)) {
    if (v !== undefined) env[k] = v;
  }
  for (const [k, v] of Object.entries(extraEnv)) {
    if (v === "__UNSET__") {
      delete env[k];
    } else {
      env[k] = v;
    }
  }

  const proc = spawnSync("bunx", ["playwright", "test", "--config", config], {
    cwd: spikeRoot,
    encoding: "utf8",
    stdio: "pipe",
    env,
  });
  return {
    output: (proc.stdout ?? "") + (proc.stderr ?? ""),
    exitCode: proc.status ?? 1,
  };
}

/** Reads reporter-output.json; returns null if missing or unparseable. */
function readReporterOutput(): ReporterOutput | null {
  if (!existsSync(reporterOutputPath)) return null;
  try {
    return JSON.parse(readFileSync(reporterOutputPath, "utf8")) as ReporterOutput;
  } catch {
    return null;
  }
}

/** Counts URLs across all recorded mappings. */
function totalUrls(output: ReporterOutput): number {
  return output.mappings.reduce((sum, m) => sum + m.urls.length, 0);
}

console.log("[experiment-08] Starting combined end-to-end experiments...");

// ============================================================================
// Sub-experiment 1: homeOnly — only home.spec.ts is affected
// ============================================================================
console.log("\n[experiment-08] --- homeOnly: selection=[home.spec.ts] ---");
writeOverride(["home.spec.ts"]);
const homeOnlyRun = runPlaywright();
console.log(homeOnlyRun.output);
const homeOnlyOutput = readReporterOutput();
const homeOnlyRecorded = homeOnlyOutput?.summary.recorded ?? -1;
const homeOnlySkipped = homeOnlyOutput?.summary.skipped ?? -1;
const homeOnlyUrls = homeOnlyOutput ? totalUrls(homeOnlyOutput) : -1;
console.log(
  `[experiment-08] homeOnly: recorded=${homeOnlyRecorded}, skipped=${homeOnlySkipped}, urls=${homeOnlyUrls}`,
);

// ============================================================================
// Sub-experiment 2: apiOnly — only api.spec.ts is affected
// ============================================================================
console.log("\n[experiment-08] --- apiOnly: selection=[api.spec.ts] ---");
writeOverride(["api.spec.ts"]);
const apiOnlyRun = runPlaywright();
console.log(apiOnlyRun.output);
const apiOnlyOutput = readReporterOutput();
const apiOnlyRecorded = apiOnlyOutput?.summary.recorded ?? -1;
const apiOnlySkipped = apiOnlyOutput?.summary.skipped ?? -1;
console.log(`[experiment-08] apiOnly: recorded=${apiOnlyRecorded}, skipped=${apiOnlySkipped}`);

// ============================================================================
// Sub-experiment 3: both — both files affected
// ============================================================================
console.log("\n[experiment-08] --- both: selection=[home.spec.ts, api.spec.ts] ---");
writeOverride(["home.spec.ts", "api.spec.ts"]);
const bothRun = runPlaywright();
console.log(bothRun.output);
const bothOutput = readReporterOutput();
const bothRecorded = bothOutput?.summary.recorded ?? -1;
const bothSkipped = bothOutput?.summary.skipped ?? -1;
console.log(`[experiment-08] both: recorded=${bothRecorded}, skipped=${bothSkipped}`);

// ============================================================================
// Sub-experiment 4: noFile — no selection file at all (full-run fallback)
// ============================================================================
console.log("\n[experiment-08] --- noFile: no selection file ---");
cleanSelection();
// Use the no-globalSetup config so globalSetup never writes a selection file.
// Also unset SOLL_SELECTION_PATH so the fixture's env-lookup misses too.
const noFileRun = runPlaywright(
  { SOLL_SELECTION_PATH: "__UNSET__" },
  join(__dirname, "playwright.config.no-globalsetup.ts"),
);
console.log(noFileRun.output);
const noFileOutput = readReporterOutput();
const noFileRecorded = noFileOutput?.summary.recorded ?? -1;
const noFileSkipped = noFileOutput?.summary.skipped ?? -1;
console.log(`[experiment-08] noFile: recorded=${noFileRecorded}, skipped=${noFileSkipped}`);

// ============================================================================
// Evaluate hypotheses
// ============================================================================
const h1 = homeOnlyRecorded === 1 && homeOnlySkipped === 1;
const h2 = apiOnlyRecorded === 1 && apiOnlySkipped === 1;
const h3 = bothRecorded === 2 && bothSkipped === 0;
const h4 = noFileRecorded === 2 && noFileSkipped === 0;
const h5 = homeOnlyUrls > 0; // recorded test actually captured URLs

const hypothesis = h1 && h2 && h3 && h4 && h5 ? "confirmed" : "rejected";

const diagnostics: string[] = [];
if (!h1)
  diagnostics.push(
    `homeOnly FAILED: recorded=${homeOnlyRecorded} (want 1), skipped=${homeOnlySkipped} (want 1)`,
  );
if (!h2)
  diagnostics.push(
    `apiOnly FAILED: recorded=${apiOnlyRecorded} (want 1), skipped=${apiOnlySkipped} (want 1)`,
  );
if (!h3)
  diagnostics.push(
    `both FAILED: recorded=${bothRecorded} (want 2), skipped=${bothSkipped} (want 0)`,
  );
if (!h4)
  diagnostics.push(
    `noFile FAILED: recorded=${noFileRecorded} (want 2), skipped=${noFileSkipped} (want 0)`,
  );
if (!h5) diagnostics.push(`homeOnly URL recording FAILED: urls=${homeOnlyUrls} (want >0)`);

const evidence =
  hypothesis === "confirmed"
    ? [
        `homeOnly: 1 recorded, 1 skipped, ${homeOnlyUrls} URLs captured`,
        `apiOnly: 1 recorded, 1 skipped`,
        `both: 2 recorded, 0 skipped`,
        `noFile: 2 recorded, 0 skipped (full-run fallback confirmed)`,
      ].join("; ")
    : diagnostics.join("; ");

const result = {
  hypothesis,
  homeOnly: {
    recorded: homeOnlyRecorded,
    skipped: homeOnlySkipped,
    urls: homeOnlyUrls,
    expected: "1 recorded, 1 skipped",
  },
  apiOnly: {
    recorded: apiOnlyRecorded,
    skipped: apiOnlySkipped,
    expected: "1 recorded, 1 skipped",
  },
  both: {
    recorded: bothRecorded,
    skipped: bothSkipped,
    expected: "2 recorded, 0 skipped",
  },
  noFile: {
    recorded: noFileRecorded,
    skipped: noFileSkipped,
    expected: "2 recorded, 0 skipped",
  },
  evidence,
};

writeFileSync(resultPath, JSON.stringify(result, null, 2) + "\n", "utf8");
console.log("\n[experiment-08] result.json written:");
console.log(JSON.stringify(result, null, 2));

process.exit(0);
