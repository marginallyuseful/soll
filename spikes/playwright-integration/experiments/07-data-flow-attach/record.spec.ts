/**
 * Experiment 07 test file.
 *
 * Two tests that exercise the fixture→reporter data channel:
 *
 *   1. "navigate home" — loads `/`, waits for networkidle, asserts the title.
 *      Expected to record at least 4 URLs: /, /app.js, /style.css, /api/data.
 *
 *   2. "navigate to nonexistent" — loads `/nothing`, expects a 404 response.
 *      Expected to record exactly 1 URL: /nothing.
 *
 * Having two tests with distinct URL sets lets `run.ts` verify H5
 * (no cross-contamination between attachments).
 */

import { test, expect } from "./fixtures";

test("navigate home", async ({ page }) => {
  await page.goto("/");
  await page.waitForLoadState("networkidle");
  await expect(page).toHaveTitle("Spike App");
});

test("navigate to nonexistent", async ({ page }) => {
  const response = await page.goto("/nothing");
  expect(response?.status()).toBe(404);
});
