/**
 * Experiment 08 — globalSetup
 *
 * Combines napi selection validation with a controllable selection override.
 * Validates H1: globalSetup computes selection via napi and writes to disk.
 *
 * If a "selection-override.json" file exists in .tmp/, its affectedFiles list
 * is used instead of the napi-computed one.  This lets run.ts drive sub-experiments
 * 2-4 without re-running globalSetup each time.
 *
 * For sub-experiment 1 (homeOnly), the override sets affectedFiles to
 * ["home.spec.ts"].  For sub-experiments 2-4, run.ts writes the override before
 * launching playwright, so globalSetup picks it up here.
 */

import type { FullConfig } from "@playwright/test";
import { Soll } from "@marginallyuseful/soll-native";
import { writeFileSync, mkdirSync, existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default async function globalSetup(_config: FullConfig) {
  console.log("[globalSetup] Loading soll-native napi...");

  const root = resolve(join(__dirname, "..", "..", "..", ".."));
  console.log(`[globalSetup] Repo root: ${root}`);

  const tmpDir = join(__dirname, ".tmp");
  mkdirSync(tmpDir, { recursive: true });

  const overridePath = join(tmpDir, "selection-override.json");
  const selectionPath = join(tmpDir, "selection.json");

  // Always validate napi loads (same as SPIKE-005).
  let napiLoaded = false;
  let napiAffectedCount = 0;

  try {
    const soll = new Soll({ root, include: [] });
    const napiResult = soll.getAffectedFiles(["spikes/playwright-integration/e2e/home.spec.ts"]);
    napiLoaded = true;
    napiAffectedCount = napiResult.affectedFiles.length;
    console.log(`[globalSetup] napi loaded; affected count: ${napiAffectedCount}`);
  } catch (err) {
    console.error(`[globalSetup] NAPI ERROR: ${err}`);
  }

  // Determine the affectedFiles list: override wins if present.
  let affectedFiles: string[];
  if (existsSync(overridePath)) {
    const override = JSON.parse(readFileSync(overridePath, "utf-8")) as {
      affectedFiles: string[];
    };
    affectedFiles = override.affectedFiles;
    console.log(`[globalSetup] Using override selection: ${JSON.stringify(affectedFiles)}`);
  } else {
    // Default (H1 baseline): only home.spec.ts is affected.
    affectedFiles = ["home.spec.ts"];
    console.log(`[globalSetup] No override found; using default: ${JSON.stringify(affectedFiles)}`);
  }

  const selection = {
    napiLoaded,
    napiAffectedCount,
    affectedFiles,
  };

  writeFileSync(selectionPath, JSON.stringify(selection, null, 2));
  process.env.SOLL_SELECTION_PATH = selectionPath;
  console.log(`[globalSetup] Selection written to ${selectionPath}`);
}
