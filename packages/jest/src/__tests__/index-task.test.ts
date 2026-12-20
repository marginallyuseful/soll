import { describe, test, expect, mock, beforeEach } from "bun:test";

const mockGetAffectedTestFiles = mock(
  (_changedFiles?: string[]): { affectedFiles: { path: string }[]; diagnostics: unknown[] } => ({
    affectedFiles: [],
    diagnostics: [],
  }),
);

mock.module("-/crates/napi/src/index.ts", () => ({
  Soll: class MockSoll {
    graph = { fileCount: 0, edgeCount: 0, diagnostics: [] };
    getAffectedTestFiles = mockGetAffectedTestFiles;
    getFiles = (): string[] => [];
  },
  getGitRoot: () => "/repo",
  getChangedFiles: (): string[] => [],
}));

const realIndexSpecifier = "-/packages/jest/src/index.ts?task-selection";
const { getAffectedTests } = (await import(
  realIndexSpecifier
)) as typeof import("-/packages/jest/src/index.ts");

beforeEach(() => {
  mockGetAffectedTestFiles.mockClear();
});

describe("jest index — task selection", () => {
  test("selects through getAffectedTestFiles", () => {
    getAffectedTests({
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/a.ts"],
      tests: [],
    });
    expect(mockGetAffectedTestFiles).toHaveBeenCalledWith(["/repo/src/a.ts"]);
  });

  test("returns the affected test files", () => {
    mockGetAffectedTestFiles.mockReturnValueOnce({
      affectedFiles: [{ path: "src/a.test.ts" }, { path: "src/lib.ts" }],
      diagnostics: [],
    });
    const result = getAffectedTests({
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/lib.ts"],
      tests: ["/repo/src/a.test.ts", "/repo/src/b.test.ts"],
    });
    expect(result.affectedTestFiles).toEqual(["/repo/src/a.test.ts"]);
  });
});
