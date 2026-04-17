import { defineConfig } from "vitest/config";
import * as path from "path";

export default defineConfig({
  test: {
    include: ["src/__tests__/**/*.test.ts"],
    exclude: ["src/__tests__/**/*.oss.test.ts"],
  },
  resolve: {
    alias: {
      "-/": path.resolve(__dirname, "..", "..") + "/",
    },
  },
});
