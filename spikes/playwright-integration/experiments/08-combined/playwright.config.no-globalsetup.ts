/**
 * Playwright config for experiment 08 — no-globalSetup variant.
 *
 * Used by the noFile sub-experiment to verify that when no selection file
 * exists at all, the fixture falls back to running every test (full-run).
 *
 * Identical to playwright.config.ts except globalSetup is omitted.
 */

import { defineConfig } from "@playwright/test";
import { dirname, join } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  testDir: __dirname,
  testMatch: "*.spec.ts",
  reporter: [["line"], [join(__dirname, "reporter.ts")]],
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
