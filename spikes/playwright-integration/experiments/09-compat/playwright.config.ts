/**
 * Playwright config for experiment 09.
 *
 * Extends the 08-combined config with all three browsers (chromium, firefox,
 * webkit) so cross-browser compatibility can be tested from this single config.
 * The globalSetup, reporter, and fixtures are all reused from 08-combined.
 *
 * testDir and testMatch point at 08-combined so the same spec files are used
 * without duplication.
 */

import { defineConfig } from "@playwright/test";
import { dirname, join } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));
const combined = join(__dirname, "../08-combined");

export default defineConfig({
  globalSetup: join(combined, "global-setup.ts"),
  testDir: combined,
  testMatch: "*.spec.ts",
  reporter: [["line"], [join(combined, "reporter.ts")]],
  webServer: {
    command: `bun run ${join(combined, "../..", "server.ts")}`,
    url: "http://localhost:3999",
    reuseExistingServer: true,
  },
  use: {
    baseURL: "http://localhost:3999",
  },
  projects: [
    { name: "chromium", use: { browserName: "chromium" } },
    { name: "firefox", use: { browserName: "firefox" } },
    { name: "webkit", use: { browserName: "webkit" } },
  ],
});
