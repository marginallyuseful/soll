/**
 * Experiment 08 — api test.
 *
 * This file is NOT in the default selection (homeOnly), so it should be skipped
 * when selection contains only ["home.spec.ts"].  In apiOnly and both
 * sub-experiments it runs and records URLs.
 */

import { test, expect } from "./fixtures";

test("api endpoint works", async ({ page }) => {
  await page.goto("/");
  await page.waitForLoadState("networkidle");
  await expect(page.locator("#data")).toContainText("a");
});
