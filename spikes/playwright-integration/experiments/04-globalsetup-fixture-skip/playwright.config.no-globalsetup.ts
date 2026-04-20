/**
 * Playwright config for experiment 04 H4 sub-test.
 *
 * Identical to playwright.config.ts but WITHOUT globalSetup, so
 * SOLL_SELECTION_PATH is never set. The fixture must fall back to reading
 * .tmp/selection.json directly to prove H4.
 */

import { defineConfig } from "@playwright/test";
import { dirname, join } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  testDir: __dirname,
  reporter: [["line"]],
  webServer: {
    command: `bun run ${join(__dirname, "../..", "server.ts")}`,
    url: "http://localhost:3999",
    reuseExistingServer: true,
  },
  use: {
    baseURL: "http://localhost:3999",
  },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
});
