/**
 * Playwright config for experiment 08.
 *
 * Combines all three mechanisms validated in previous spikes:
 *   - globalSetup (SPIKE-005): loads napi, writes selection to .tmp/selection.json
 *   - Auto-fixture (SPIKE-004/006): skips unaffected tests, records URLs
 *   - Custom reporter (SPIKE-008): reads attachments in onTestEnd
 *
 * testDir points at this directory; testMatch limits discovery to *.spec.ts so
 * that run.ts and config files are not treated as tests.
 */

import { defineConfig } from "@playwright/test";
import { dirname, join } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  globalSetup: join(__dirname, "global-setup.ts"),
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
