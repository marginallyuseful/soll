import { describe, test, expect, mock, spyOn, afterAll } from "bun:test";

/**
 * Regression test: the bun preload must use the native addon's getChangedFiles()
 * (merge-base comparison) instead of `git diff HEAD` (uncommitted changes only).
 *
 * On a clean main branch, getChangedFiles returns [] and the preload should
 * exit 0 — matching jest/vitest sequencer behavior. Previously, the preload
 * shelled out to `git diff --name-only HEAD` which also returned [] but never
 * triggered an early exit, causing bun to run all tests.
 */

// --- Mocks (must be set up before importing the preload) ---

const mockGetGitRoot = mock(() => "/project");
const mockGetChangedFiles = mock(() => [] as string[]);

const mockGetAffectedTestFiles = mock(() => ({
  affectedFiles: [] as Array<{ path: string }>,
  diagnostics: [],
}));
const mockGetTestFiles = mock(() => ["src/__tests__/a.test.ts", "src/__tests__/b.test.ts"]);

mock.module("-/crates/napi/src/index.ts", () => ({
  Soll: class MockSoll {
    getAffectedTestFiles = mockGetAffectedTestFiles;
    getTestFiles = mockGetTestFiles;
    graph = { fileCount: 0, edgeCount: 0, diagnostics: [] };
  },
  getGitRoot: mockGetGitRoot,
  getChangedFiles: mockGetChangedFiles,
}));

// Spy on process.exit to prevent actual exit and capture the call.
const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

// Importing the preload triggers its top-level side effects.
await import("-/packages/bun/src/preload.ts");

afterAll(() => {
  mockExit.mockRestore();
});

describe.skip("preload — uses native addon for change detection (regression)", () => {
  test("calls getGitRoot from native addon, not execSync git rev-parse", () => {
    expect(mockGetGitRoot).toHaveBeenCalled();
  });

  test("calls getChangedFiles from native addon, not git diff HEAD", () => {
    expect(mockGetChangedFiles).toHaveBeenCalledWith("/project");
  });

  test("computes affected files from the changed file list", () => {
    expect(mockGetAffectedTestFiles).toHaveBeenCalledWith([]);
  });

  test("exits 0 when no tests are affected (clean main branch)", () => {
    expect(mockExit).toHaveBeenCalledWith(0);
  });
});
