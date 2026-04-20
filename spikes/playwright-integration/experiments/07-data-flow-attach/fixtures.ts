/**
 * Custom fixtures for experiment 07.
 *
 * Extends the base Playwright `test` with an auto-fixture that:
 *   1. Records every response URL via `page.on('response')` — URL only, no body.
 *   2. After the test body completes (`await use()`), attaches the collected URLs
 *      as a JSON blob via `testInfo.attach('_soll-recording', ...)`.
 *
 * This validates the fixture→reporter data channel: the attachment created here
 * must be visible in the reporter's `onTestEnd` callback as `result.attachments`.
 *
 * Why auto-fixture? The listener must be registered before the test body calls
 * `page.goto` so that no responses are missed.
 *
 * Why `_soll-recording` as the attachment name? The underscore prefix is a
 * convention for internal/custom reporter attachments.  H4 verifies that
 * underscore-prefixed names work with custom reporters.
 */

import { test as base, expect } from "@playwright/test";

/** Shape of the fixture added by this module. */
interface RecordingFixtures {
  /** URLs recorded during the current test. Populated after navigation completes. */
  recordedUrls: string[];
}

export const test = base.extend<RecordingFixtures>({
  recordedUrls: [
    async ({ page }, use, testInfo) => {
      const urls: string[] = [];

      /**
       * Register before the test body runs so every network request —
       * document, script, stylesheet, fetch/XHR — is captured.
       * `response.url()` is synchronous and never throws.
       */
      page.on("response", (response) => {
        urls.push(response.url());
      });

      // Run the test body.
      await use(urls);

      /**
       * After the test body completes, attach the collected URLs as JSON.
       * The `body` option accepts a string; Playwright will store it as a
       * Buffer in `result.attachments[i].body`.
       */
      await testInfo.attach("_soll-recording", {
        body: JSON.stringify(urls),
        contentType: "application/json",
      });
    },
    { auto: true },
  ],
});

export { expect };
