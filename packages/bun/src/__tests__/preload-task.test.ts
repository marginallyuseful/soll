import { describe, test, expect, mock, spyOn, afterAll } from "bun:test";

const mockGetAffectedTestFiles = mock(
  (_changedFiles?: string[]): { affectedFiles: { path: string }[]; diagnostics: unknown[] } => ({
    affectedFiles: [],
    diagnostics: [],
  }),
);

mock.module("-/crates/napi/src/index.ts", () => ({
  Soll: class MockSoll {
    getAffectedTestFiles = mockGetAffectedTestFiles;
    getTestFiles = (): string[] => [];
    graph = { fileCount: 0, edgeCount: 0, diagnostics: [] };
  },
  getGitRoot: () => "/project",
  getChangedFiles: () => ["src/a.ts"],
}));

const preloadSpecifier = "-/packages/bun/src/preload.ts?task-selection";

const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

await import(preloadSpecifier);

afterAll(() => {
  mockExit.mockRestore();
});

describe("preload — task selection", () => {
  test("selects through getAffectedTestFiles", () => {
    expect(mockGetAffectedTestFiles).toHaveBeenCalledWith(["src/a.ts"]);
  });
});
