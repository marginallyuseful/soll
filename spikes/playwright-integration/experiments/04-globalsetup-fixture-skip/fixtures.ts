/**
 * Custom fixtures for experiment 04.
 *
 * Extends the base Playwright `test` with an auto-fixture `sollSelection` that
 * reads an affected-file list from the path written by globalSetup.
 *
 * Resolution order:
 *   1. process.env.SOLL_SELECTION_PATH (H3 — env propagation from globalSetup)
 *   2. Known relative path .tmp/selection.json (H4 — file-based fallback)
 *
 * When neither source resolves, every test runs normally (graceful fallback).
 */

import { test as base, expect } from "@playwright/test";
import { readFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));

/** Parsed shape of the selection file produced by global-setup.ts. */
interface Selection {
  affectedFiles: string[];
}

/**
 * Loads the selection file from either the env var path or the known fallback.
 * Returns null when no file is found, signalling "run all tests".
 */
function loadSelection(): Selection | null {
  // H3: env var set by globalSetup
  const envPath = process.env.SOLL_SELECTION_PATH;
  if (envPath && existsSync(envPath)) {
    console.log(`[fixture] Reading selection from env: ${envPath}`);
    return JSON.parse(readFileSync(envPath, "utf-8")) as Selection;
  }

  // H4: known file-based fallback
  const knownPath = join(__dirname, ".tmp", "selection.json");
  if (existsSync(knownPath)) {
    console.log(`[fixture] Reading selection from known path: ${knownPath}`);
    return JSON.parse(readFileSync(knownPath, "utf-8")) as Selection;
  }

  return null;
}

export const test = base.extend<{ sollSelection: void }>({
  sollSelection: [
    async ({}, use, testInfo) => {
      const selection = loadSelection();
      if (selection !== null) {
        const testFile = testInfo.file.split("/").pop()!;
        if (!selection.affectedFiles.includes(testFile)) {
          testInfo.skip(true, "soll: not affected");
        }
      }
      await use();
    },
    { auto: true },
  ],
});

export { expect };
