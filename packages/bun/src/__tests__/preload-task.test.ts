import { describe, test, expect, mock, spyOn, afterAll } from "bun:test";

const mockGetAffectedFiles = mock(
  (
    _changedFiles?: string[],
    _options?: { task?: string },
  ): { affectedFiles: { path: string }[]; diagnostics: unknown[] } => ({
    affectedFiles: [],
    diagnostics: [],
  }),
);

mock.module("-/crates/napi/src/index.ts", () => ({
  Soll: class MockSoll {
    getAffectedFiles = mockGetAffectedFiles;
    getTestFiles = (): string[] => [];
    graph = { fileCount: 0, edgeCount: 0, diagnostics: [] };
  },
  getGitRoot: () => "/project",
  getChangedFiles: () => ["src/a.ts"],
}));

const mockExit = spyOn(process, "exit").mockImplementation(() => undefined as never);

await import("-/packages/bun/src/preload.ts");

afterAll(() => {
  mockExit.mockRestore();
});

describe("preload — task selection", () => {
  test("selects with the test task", () => {
    expect(mockGetAffectedFiles).toHaveBeenCalledWith(["src/a.ts"], { task: "test" });
  });
});
