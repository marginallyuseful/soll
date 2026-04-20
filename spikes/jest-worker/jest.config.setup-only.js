/**
 * Jest config: setupFiles only (no setupFilesAfterFramework).
 * Tests whether setupFiles can subscribe to diagnostics_channel
 * and whether it has access to any test file identification.
 */
export default {
  transform: {
    "^.+\\.tsx?$": ["@swc/jest"],
  },
  testMatch: ["<rootDir>/*.test.ts"],
  setupFiles: ["./setup-recorder.ts"],
  maxWorkers: 2,
};
