/**
 * Playwright config for experiment 03.
 *
 * Mirrors the root `playwright.config.ts` but sets `testDir` to the current
 * experiment directory so that `home.spec.ts` is discoverable.
 */

import { defineConfig } from "@playwright/test";
import { dirname, join } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  testDir: __dirname,
  webServer: {
    command: `bun run ${join(dirname(fileURLToPath(import.meta.url)), "../..", "server.ts")}`,
    url: "http://localhost:3999",
    reuseExistingServer: true,
  },
  use: {
    baseURL: "http://localhost:3999",
  },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
});
