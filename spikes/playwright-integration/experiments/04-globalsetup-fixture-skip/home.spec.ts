/**
 * Experiment 04 test file.
 *
 * Imports `test` from the local fixtures module so the `sollSelection`
 * auto-fixture is active for every test in this file.
 *
 * When globalSetup sets affectedFiles to ["other.spec.ts"] this file's tests
 * should be skipped — proving the full globalSetup → env → fixture pipeline.
 */

import { test, expect } from "./fixtures";

test("home page has correct title", async ({ page }) => {
  await page.goto("/");
  await expect(page).toHaveTitle("Spike App");
});
