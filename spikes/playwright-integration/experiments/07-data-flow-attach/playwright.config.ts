/**
 * Playwright config for experiment 07.
 *
 * Points `testDir` at this experiment directory and registers both the
 * built-in line reporter (for readable CI output) and the custom
 * `DataFlowReporter` that reads `result.attachments` in `onTestEnd`.
 *
 * The webServer block starts the Bun development server so the tests can
 * navigate to real URLs served from `public/`.
 */

import { defineConfig } from "@playwright/test";
import { dirname, join } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  testDir: __dirname,
  reporter: [
    ["line"],
    [join(__dirname, "reporter.ts")],
  ],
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
