import { defineConfig } from "@playwright/test";
import { fileURLToPath } from "url";
import { join, dirname } from "path";

const __dirname = dirname(fileURLToPath(import.meta.url));

export default defineConfig({
  testDir: join(__dirname, "../../e2e"),
  reporter: [
    ["list"],
    [join(__dirname, "reporter.ts")],
  ],
  webServer: {
    command: "bun run ../../server.ts",
    port: 3999,
    reuseExistingServer: true,
    cwd: __dirname,
  },
  use: {
    baseURL: "http://localhost:3999",
  },
  projects: [
    { name: "chromium", use: { browserName: "chromium" } },
  ],
});
