/**
 * Experiment 03 test file.
 *
 * Imports `test` from the local fixtures module so that the `sollSelection`
 * auto-fixture is active for every test in this file.
 */

import { test, expect } from "./fixtures";

test("home page has correct title", async ({ page }) => {
  await page.goto("/");
  await expect(page).toHaveTitle("Spike App");
});

test("home page shows data from API", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator("#data")).toContainText("a");
});
