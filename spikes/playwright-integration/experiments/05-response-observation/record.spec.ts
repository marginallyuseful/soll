/**
 * Experiment 05 test file.
 *
 * Navigates to `/`, waits for all network activity to settle, then:
 *   1. Asserts that app behaviour is preserved (title correct, #data shows API result).
 *   2. Logs the recorded responses as a JSON blob that run.ts parses from stdout.
 *
 * The JSON blob format is:
 *   RESPONSES_JSON:{"responses":[...]}
 *
 * Using a sentinel prefix keeps the grep in run.ts simple and avoids false
 * positives from Playwright's own output.
 */

import { test, expect } from "./fixtures";

test("response observation — all request types captured, app behaviour preserved", async ({
  page,
  recordedResponses,
}) => {
  await page.goto("/");

  // Wait until all in-flight network requests (including the fetch('/api/data')
  // triggered by app.js) have completed.
  await page.waitForLoadState("networkidle");

  // Assert app behaviour is unchanged — the observer must not perturb the app.
  await expect(page).toHaveTitle("Spike App");
  await expect(page.locator("#data")).toContainText("a");

  // Emit the recorded responses so run.ts can parse them.
  // Using console.log keeps this side-effect-free for the test runner.
  console.log("RESPONSES_JSON:" + JSON.stringify({ responses: recordedResponses }));
});
