/**
 * Experiment 08 — home test.
 *
 * This file is marked as "affected" in the homeOnly sub-experiment, so it
 * should run (not be skipped).  The sollIntegration auto-fixture records all
 * response URLs and attaches them as "_soll-recording".
 */

import { test, expect } from "./fixtures";

test("home page loads correctly", async ({ page }) => {
  await page.goto("/");
  await expect(page).toHaveTitle("Spike App");
  await expect(page.locator("#data")).toContainText("a");
});
