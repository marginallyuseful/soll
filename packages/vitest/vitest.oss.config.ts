import { defineConfig } from "vitest/config";
import * as path from "path";

export default defineConfig({
  test: {
    include: ["src/__tests__/**/*.oss.test.ts"],
    testTimeout: 180_000,
    pool: "forks",
    poolOptions: {
      forks: { singleFork: true },
    },
  },
  resolve: {
    alias: {
      "-/": path.resolve(__dirname, "..", "..") + "/",
    },
  },
});
