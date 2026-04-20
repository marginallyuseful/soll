/**
 * Main Jest config: uses both setupFiles and setupFilesAfterEnv
 * to test which mechanisms provide test file identification and
 * diagnostics_channel isolation.
 *
 * Note: Jest uses "setupFilesAfterEnv" (not "setupFilesAfterFramework").
 */
export default {
  transform: {
    "^.+\\.tsx?$": ["@swc/jest"],
  },
  testMatch: ["<rootDir>/*.test.ts"],
  setupFiles: ["./setup-recorder.ts"],
  setupFilesAfterEnv: ["./setup-recorder-after.ts"],
  maxWorkers: 2,
};
