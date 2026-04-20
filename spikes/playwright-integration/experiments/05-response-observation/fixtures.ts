/**
 * Custom fixtures for experiment 05.
 *
 * Extends the base Playwright `test` with two fixtures:
 *   - `recordedResponses`: an auto-fixture that attaches a `page.on('response')`
 *     listener before each test and collects `{url, status, contentType}` for
 *     every response.  No body access — pure observation.
 *   - `recordedResponses`: exposed so tests can read the collected list.
 *
 * Why an auto-fixture for the listener? It must be registered before `page.goto`
 * so no responses are missed.  `auto: true` guarantees that ordering.
 */

import { test as base, expect } from "@playwright/test";

/** A single captured response record — URL, status code, and Content-Type. */
export interface ResponseRecord {
  url: string;
  status: number;
  contentType: string;
}

/** Shape of the fixture added by this module. */
interface ResponseFixtures {
  /** All responses recorded during the current test.  Read after navigation. */
  recordedResponses: ResponseRecord[];
}

export const test = base.extend<ResponseFixtures>({
  recordedResponses: [
    async ({ page }, use) => {
      const records: ResponseRecord[] = [];

      /**
       * Register the listener BEFORE the test body runs so that every in-page
       * request (document, script, stylesheet, fetch/XHR) is captured.
       * response.url() and response.status() are synchronous — they never throw.
       * response.headers() is also synchronous in Playwright.
       */
      page.on("response", (response) => {
        const contentType = response.headers()["content-type"] ?? "";
        records.push({
          url: response.url(),
          status: response.status(),
          contentType,
        });
      });

      await use(records);
    },
    { auto: true },
  ],
});

export { expect };
