/**
 * Experiment 04 — run.ts
 *
 * Proves the full globalSetup → napi → env → fixture pipeline:
 *   H1: @marginallyuseful/soll-native loads in globalSetup
 *   H2: Soll.getAffectedFiles() executes without error
 *   H3: process.env.SOLL_SELECTION_PATH set in globalSetup is visible in worker fixtures
 *   H4: File-based fallback (.tmp/selection.json) also works
 *
 * Exits 0 regardless of hypothesis outcome.
 */

import { join, dirname } from "path";
import { fileURLToPath } from "url";
import { existsSync, readFileSync } from "fs";
import { writeFile, unlink, rm } from "fs/promises";
import { spawnSync } from "child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const spikeRoot = join(__dirname, "../..");
const resultPath = join(__dirname, "result.json");
const tmpDir = join(__dirname, ".tmp");
const selectionPath = join(tmpDir, "selection.json");

/**
 * Runs playwright test for `home.spec.ts` in experiment 04 from the spike
 * root directory. Returns the combined stdout+stderr output.
 */
function runPlaywright(extraEnv: Record<string, string> = {}): string {
  const proc = spawnSync(
    "bunx",
    [
      "playwright",
      "test",
      "home.spec.ts",
      "--config",
      join(__dirname, "playwright.config.ts"),
    ],
    {
      cwd: spikeRoot,
      encoding: "utf8",
      stdio: "pipe",
      env: { ...process.env, ...extraEnv },
    },
  );
  return (proc.stdout ?? "") + (proc.stderr ?? "");
}

/**
 * Runs playwright test using the no-globalsetup variant config.
 * SOLL_SELECTION_PATH is explicitly unset so the fixture must fall back to
 * reading .tmp/selection.json directly (H4).
 */
function runPlaywrightNoGlobalSetup(): string {
  // Build an env without SOLL_SELECTION_PATH set at all.
  const env = { ...process.env };
  delete env.SOLL_SELECTION_PATH;

  const proc = spawnSync(
    "bunx",
    [
      "playwright",
      "test",
      "home.spec.ts",
      "--config",
      join(__dirname, "playwright.config.no-globalsetup.ts"),
    ],
    {
      cwd: spikeRoot,
      encoding: "utf8",
      stdio: "pipe",
      env,
    },
  );
  return (proc.stdout ?? "") + (proc.stderr ?? "");
}

/**
 * Parses the "N passed" count from playwright's terminal output.
 * Returns 0 if no match is found.
 */
function parsePassed(output: string): number {
  const match = output.match(/(\d+)\s+passed/);
  return match ? parseInt(match[1], 10) : 0;
}

/**
 * Parses the "N skipped" count from playwright's terminal output.
 * Returns 0 if no match is found.
 */
function parseSkipped(output: string): number {
  const match = output.match(/(\d+)\s+skipped/);
  return match ? parseInt(match[1], 10) : 0;
}

/** Reads the selection file written by globalSetup, or returns null. */
function readSelection(): Record<string, unknown> | null {
  if (!existsSync(selectionPath)) return null;
  return JSON.parse(readFileSync(selectionPath, "utf-8")) as Record<string, unknown>;
}

/** Removes the .tmp directory so each sub-experiment starts fresh. */
async function cleanTmp(): Promise<void> {
  if (existsSync(tmpDir)) {
    await rm(tmpDir, { recursive: true, force: true });
  }
}

console.log("[experiment-04] Running globalSetup + napi selection experiments...");

try {
  // -------------------------------------------------------------------------
  // Primary run: globalSetup uses napi, writes selection, sets SOLL_SELECTION_PATH
  // -------------------------------------------------------------------------
  console.log("[experiment-04] Running primary test (env propagation)...");
  await cleanTmp();
  const primaryOutput = runPlaywright();
  console.log("[experiment-04] Primary output:\n" + primaryOutput);

  const primarySelection = readSelection();
  const napiLoaded = primarySelection?.napiLoaded === true;
  const affectedSetComputed =
    napiLoaded && typeof primarySelection?.affectedFileCount === "number";

  // If the fixture read from env var, it will log "[fixture] Reading selection from env:"
  const envPropagates = primaryOutput.includes("[fixture] Reading selection from env:");
  // If it fell back to file, it will log "[fixture] Reading selection from known path:"
  const fileFallbackUsed = primaryOutput.includes(
    "[fixture] Reading selection from known path:",
  );

  // globalSetup sets affectedFiles = ["other.spec.ts"], so home.spec.ts should be skipped.
  const primaryPassed = parsePassed(primaryOutput);
  const primarySkipped = parseSkipped(primaryOutput);
  const testWasSkipped = primarySkipped > 0 && primaryPassed === 0;

  // -------------------------------------------------------------------------
  // H4 file fallback: the selection file already exists from the primary run.
  // Run with a config that has NO globalSetup, so SOLL_SELECTION_PATH is never
  // set, and we verify the fixture reads the file directly via the known path.
  // -------------------------------------------------------------------------
  console.log("[experiment-04] Running H4 file-fallback test (no globalSetup)...");
  // .tmp/selection.json already present from the primary run.
  // Use the no-globalsetup variant config (inline via --config option won't work
  // easily, so we pass an env var that disables the env path lookup instead).
  // To truly test H4 we run without setting SOLL_SELECTION_PATH and without
  // running globalSetup — we do this by running with a separate config file.
  const fallbackOutput = runPlaywrightNoGlobalSetup();
  console.log("[experiment-04] File-fallback output:\n" + fallbackOutput);
  const fileFallbackWorks = fallbackOutput.includes(
    "[fixture] Reading selection from known path:",
  );
  const fallbackSkipped = parseSkipped(fallbackOutput);

  // -------------------------------------------------------------------------
  // Evaluate hypotheses
  // -------------------------------------------------------------------------
  const h1 = napiLoaded;
  const h2 = affectedSetComputed;
  const h3 = envPropagates && testWasSkipped;
  const h4 = fileFallbackWorks && fallbackSkipped > 0;

  const hypothesis = h1 && h2 && h3 && h4 ? "confirmed" : "rejected";

  const diagnostics: string[] = [];
  if (!h1) diagnostics.push("H1 FAILED: napi did not load");
  if (!h2) diagnostics.push("H2 FAILED: getAffectedFiles did not execute");
  if (!h3)
    diagnostics.push(
      `H3 FAILED: env propagation=${envPropagates}, testSkipped=${testWasSkipped}`,
    );
  if (!h4)
    diagnostics.push(
      `H4 FAILED: fileFallbackWorks=${fileFallbackWorks}, fallbackSkipped=${fallbackSkipped}`,
    );

  const evidence = hypothesis === "confirmed"
    ? [
        `napi loaded in globalSetup`,
        `getAffectedFiles returned ${String(primarySelection?.affectedFileCount)} affected files`,
        `SOLL_SELECTION_PATH env var propagated to worker fixture`,
        `home.spec.ts was skipped (${primarySkipped} skipped, ${primaryPassed} passed)`,
        `file-based fallback also skipped tests (${fallbackSkipped} skipped)`,
      ].join("; ")
    : diagnostics.join("; ");

  const result = {
    hypothesis,
    napiLoads: h1,
    affectedSetComputed: h2,
    envPropagates: h3,
    fileFallbackWorks: h4,
    affectedFileCount:
      typeof primarySelection?.affectedFileCount === "number"
        ? primarySelection.affectedFileCount
        : null,
    diagnostics,
    evidence,
    selectionFileContents: primarySelection,
  };

  await writeFile(resultPath, JSON.stringify(result, null, 2) + "\n", "utf8");
  console.log("[experiment-04] result.json written:");
  console.log(JSON.stringify(result, null, 2));
} finally {
  // Leave .tmp in place for inspection; it is gitignored.
}

process.exit(0);
