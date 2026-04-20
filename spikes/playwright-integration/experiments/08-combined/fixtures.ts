/**
 * Combined fixtures for experiment 08.
 *
 * Extends base Playwright `test` with a single auto-fixture `sollIntegration`
 * that does BOTH:
 *   1. Selection — skip tests whose file is not in affectedFiles.
 *   2. Recording — capture response URLs via page.on('response') for tests
 *      that DO run, then attach the list as "_soll-recording".
 *
 * Why combine into one fixture? A single auto-fixture guarantees ordering: the
 * page.on('response') listener is registered before any navigation, and the
 * attachment is written after the test body completes.  Skipped tests never
 * reach the recording path.
 *
 * Resolution order for selection:
 *   1. process.env.SOLL_SELECTION_PATH (set by globalSetup)
 *   2. Known relative path .tmp/selection.json (graceful fallback)
 *   3. null — run all tests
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
 * Loads the selection file from the env var path or the known fallback.
 * Returns null when no file is available, meaning "run all tests".
 */
function loadSelection(): Selection | null {
  const envPath = process.env.SOLL_SELECTION_PATH;
  if (envPath && existsSync(envPath)) {
    return JSON.parse(readFileSync(envPath, "utf-8")) as Selection;
  }

  const knownPath = join(__dirname, ".tmp", "selection.json");
  if (existsSync(knownPath)) {
    return JSON.parse(readFileSync(knownPath, "utf-8")) as Selection;
  }

  return null;
}

export const test = base.extend<{ sollIntegration: void }>({
  sollIntegration: [
    async ({ page }, use, testInfo) => {
      // --- Selection ---
      const selection = loadSelection();
      if (selection !== null) {
        const testFile = testInfo.file.split("/").pop()!;
        if (!selection.affectedFiles.includes(testFile)) {
          testInfo.skip(true, "soll: not affected");
          await use();
          return;
        }
      }

      // --- Recording (only for tests that will run) ---
      const urls: string[] = [];
      page.on("response", (response) => {
        urls.push(response.url());
      });

      await use();

      // --- Attach recordings ---
      await testInfo.attach("_soll-recording", {
        body: JSON.stringify(urls),
        contentType: "application/json",
      });
    },
    { auto: true },
  ],
});

export { expect };
