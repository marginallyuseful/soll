/**
 * Jest config: setupFilesAfterEnv only (no setupFiles).
 * Tests whether setupFilesAfterEnv has expect.getState().testPath
 * and can subscribe to diagnostics_channel.
 */
export default {
  transform: {
    "^.+\\.tsx?$": ["@swc/jest"],
  },
  testMatch: ["<rootDir>/*.test.ts"],
  setupFilesAfterEnv: ["./setup-recorder-after.ts"],
  maxWorkers: 2,
};
