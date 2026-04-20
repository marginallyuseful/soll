/**
 * Playwright config for experiment 05.
 *
 * Mirrors the root `playwright.config.ts` but sets `testDir` to the current
 * experiment directory so that `record.spec.ts` is discoverable.
 * Enables verbose reporter output so that `console.log` calls inside tests
 * are printed to stdout and can be parsed by run.ts.
 */

import { defineConfig } from "@playwright/test";
import { dirname, join } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  testDir: __dirname,
  reporter: [["line"], ["json", { outputFile: join(__dirname, "test-output.json") }]],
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
