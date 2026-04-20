/**
 * Playwright config for experiment 04.
 *
 * Adds a `globalSetup` pointing to `./global-setup.ts` so that the napi
 * integration is exercised before any test worker starts.
 *
 * Uses the `line` reporter to capture console.log output from both globalSetup
 * and the fixture, making it inspectable by run.ts.
 */

import { defineConfig } from "@playwright/test";
import { dirname, join } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  globalSetup: join(__dirname, "global-setup.ts"),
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
