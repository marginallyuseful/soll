/**
 * Custom fixtures for experiment 03.
 *
 * Extends the base Playwright `test` with an auto-fixture `sollSelection` that
 * reads an affected-file list from disk and calls `testInfo.skip()` when the
 * current test file is not in that list.  When the file does not exist every
 * test runs normally (graceful fallback).
 */

import { test as base, expect } from "@playwright/test";
import { readFileSync, existsSync } from "node:fs";

/** Path where the affected-file list is written by the runner. */
const AFFECTED_FILE = "/tmp/soll-spike-affected.json";

/**
 * Reads the affected-file list from disk.
 * Returns a Set of file names (basename only) when the file exists, or null
 * when it does not — null means "run everything".
 */
function getAffectedTests(): Set<string> | null {
  if (!existsSync(AFFECTED_FILE)) return null;
  const data = JSON.parse(readFileSync(AFFECTED_FILE, "utf-8"));
  return new Set(data.affected as string[]);
}

export const test = base.extend<{ sollSelection: void }>({
  sollSelection: [
    async ({}, use, testInfo) => {
      const affected = getAffectedTests();
      if (affected !== null) {
        const testFile = testInfo.file.split("/").pop()!;
        if (!affected.has(testFile)) {
          testInfo.skip(true, "soll: not affected by current changes");
        }
      }
      await use();
    },
    { auto: true },
  ],
});

export { expect };
