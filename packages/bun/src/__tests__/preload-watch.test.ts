import { describe, test, expect, mock, spyOn, afterAll } from "bun:test";

/**
 * Watch mode compatibility: the preload must NOT call process.exit(0) when
 * running under `bun test --watch`, even when no tests are affected.
 *
 * Watch mode needs the process to stay alive so it can re-evaluate on file
 * changes. The plugin-based filtering (replacing non-affected test files with
 * `export {}`) already handles the no-affected-tests case correctly.
 *
 * This test must run in isolation (separate bun test invocation) because the
 * preload executes as a top-level side effect on first import, and bun caches
 * modules across test files in the same run. The --watch argv must be set
 * before the preload is first loaded.
 */

// Simulate --watch flag before importing the preload.
process.argv.push("--watch");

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

const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

await import("-/packages/bun/src/preload.ts");

afterAll(() => {
  mockExit.mockRestore();
  const idx = process.argv.indexOf("--watch");
  if (idx !== -1) process.argv.splice(idx, 1);
});

describe("preload — watch mode compatibility", () => {
  test("does NOT exit when --watch is present and no tests are affected", () => {
    expect(mockExit).not.toHaveBeenCalled();
  });
});
