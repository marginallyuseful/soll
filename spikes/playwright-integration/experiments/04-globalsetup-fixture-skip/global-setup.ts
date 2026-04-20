/**
 * Experiment 04 — globalSetup
 *
 * Proves H1 and H2: that @marginallyuseful/soll-native loads correctly in a
 * Playwright globalSetup context and that Soll.getAffectedFiles() executes
 * without error.
 *
 * Writes the computed selection to .tmp/selection.json and sets
 * process.env.SOLL_SELECTION_PATH for worker fixture access (H3).
 */

import type { FullConfig } from "@playwright/test";
import { Soll } from "@marginallyuseful/soll-native";
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default async function globalSetup(_config: FullConfig) {
  console.log("[globalSetup] Loading soll-native napi...");

  // H1: Test that napi loads — import at top of file; if it throws, globalSetup fails.
  const root = resolve(join(__dirname, "..", "..", "..", ".."));
  console.log(`[globalSetup] Repo root: ${root}`);

  const tmpDir = join(__dirname, ".tmp");
  mkdirSync(tmpDir, { recursive: true });
  const selectionPath = join(tmpDir, "selection.json");

  try {
    // H2: Test that Soll instance can be created and getAffectedFiles works.
    // Use empty include (auto-discover via git) and a single simulated changed file.
    const soll = new Soll({ root, include: [] });
    const result = soll.getAffectedFiles([
      "spikes/playwright-integration/e2e/home.spec.ts",
    ]);
    console.log(`[globalSetup] Affected files: ${result.affectedFiles.length}`);
    console.log(`[globalSetup] Diagnostics: ${result.diagnostics.length}`);

    // Write selection to disk. Override affectedFiles to "other.spec.ts" so that
    // home.spec.ts gets skipped in the fixture — proving the pipeline works.
    const selection = {
      napiLoaded: true,
      affectedFileCount: result.affectedFiles.length,
      diagnosticCount: result.diagnostics.length,
      affectedFiles: ["other.spec.ts"],
    };

    writeFileSync(selectionPath, JSON.stringify(selection, null, 2));

    // H3: Set env var so test worker fixtures can locate the file.
    process.env.SOLL_SELECTION_PATH = selectionPath;
    console.log(`[globalSetup] Selection written to ${selectionPath}`);
  } catch (err) {
    console.error(`[globalSetup] NAPI ERROR: ${err}`);
    // Still write a selection file so run.ts can report the failure outcome.
    writeFileSync(
      selectionPath,
      JSON.stringify({
        napiLoaded: false,
        error: String(err),
        affectedFiles: [],
      }),
    );
    process.env.SOLL_SELECTION_PATH = selectionPath;
  }
}
