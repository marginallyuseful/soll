import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  webServer: {
    command: "bun run server.ts",
    port: 3999,
    reuseExistingServer: true,
  },
  use: {
    baseURL: "http://localhost:3999",
  },
  projects: [
    { name: "chromium", use: { browserName: "chromium" } },
  ],
});
