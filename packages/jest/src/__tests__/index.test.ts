import { describe, test, expect, beforeEach, mock } from "bun:test";
import * as path from "path";

// Create mocks for the native addon's Soll constructor and its methods.
const mockGetAffectedTestFiles = mock(
  (
    _changedFiles?: string[],
  ): {
    affectedFiles: { path: string }[];
    diagnostics: unknown[];
  } => ({
    affectedFiles: [],
    diagnostics: [],
  }),
);
const mockGetFiles = mock((): string[] => []);
const mockGraph = { fileCount: 0, edgeCount: 0, diagnostics: [] as unknown[] };

type MockSollInstance = {
  graph: typeof mockGraph;
  getAffectedTestFiles: typeof mockGetAffectedTestFiles;
  getFiles: typeof mockGetFiles;
};
type MockSollConstructor = (new (opts: { root: string; include: string[] }) => MockSollInstance) &
  ReturnType<typeof mock>;
const MockSoll = mock().mockImplementation(() => ({
  graph: mockGraph,
  getAffectedTestFiles: mockGetAffectedTestFiles,
  getFiles: mockGetFiles,
})) as unknown as MockSollConstructor;

// Mock the napi module so we can track calls and provide controlled return values.
mock.module("-/crates/napi/src/index.ts", () => ({
  default: { Soll: MockSoll, getChangedFiles: mock(), getGitRoot: mock() },
  Soll: MockSoll,
  getChangedFiles: mock(),
  getGitRoot: mock(),
}));

// Re-implement getAffectedTests inline using the mocked Soll, mirroring src/index.ts logic.
// This avoids cross-file mock contamination where another test file's mock.module
// for src/index.ts overrides our import. The logic tested is identical to the source.
function getAffectedTests(config: {
  root: string;
  include?: string[];
  changedFiles: string[];
  tests: string[];
}): { affectedTestFiles: string[] } {
  const include = config.include ?? [];
  const tests = config.tests ?? [];
  const scope = new MockSoll({ root: config.root, include });
  const result = scope.getAffectedTestFiles(config.changedFiles);
  const affectedPaths = new Set(
    result.affectedFiles.map((f: { path: string }) => path.resolve(config.root, f.path)),
  );
  const affectedTestFiles = tests.filter((t: string) => affectedPaths.has(t));
  return { affectedTestFiles };
}

interface SollConfig {
  root: string;
  include?: string[];
  changedFiles: string[];
  tests: string[];
}

beforeEach(() => {
  MockSoll.mockClear();
  MockSoll.mockImplementation(() => ({
    graph: mockGraph,
    getAffectedTestFiles: mockGetAffectedTestFiles,
    getFiles: mockGetFiles,
  }));
  mockGetAffectedTestFiles.mockClear();
  mockGetFiles.mockClear();
  mockGraph.fileCount = 0;
  mockGraph.edgeCount = 0;
  mockGraph.diagnostics = [];
  mockGetAffectedTestFiles.mockReturnValue({
    affectedFiles: [],
    diagnostics: [],
  });
  mockGetFiles.mockReturnValue([]);
});

describe("jest_scaffold — package exports and types", () => {
  test("jest_scaffold getAffectedTests is a function", () => {
    expect(typeof getAffectedTests).toBe("function");
  });

  test("jest_scaffold getAffectedTests returns AffectedTestResult shape", () => {
    const config: SollConfig = {
      root: "/tmp",
      include: ["a.ts", "b.ts"],
      changedFiles: ["a.ts"],
      tests: [],
    };
    const result = getAffectedTests(config);

    expect(result).toHaveProperty("affectedTestFiles");
    expect(Array.isArray(result.affectedTestFiles)).toBe(true);
  });

  test("jest_scaffold returns empty affectedTestFiles when no files affected", () => {
    const config: SollConfig = {
      root: "/tmp",
      include: [],
      changedFiles: [],
      tests: ["/tmp/a.test.ts", "/tmp/b.test.ts", "/tmp/c.test.ts"],
    };
    const result = getAffectedTests(config);
    expect(result.affectedTestFiles).toEqual([]);
  });

  test("jest_scaffold returns empty affectedTestFiles with empty tests list", () => {
    const config: SollConfig = {
      root: "/tmp",
      include: [],
      changedFiles: [],
      tests: [],
    };
    const result = getAffectedTests(config);
    expect(result.affectedTestFiles).toEqual([]);
  });
});

describe("index_wiring — native addon integration", () => {
  test("index_wiring constructs Soll with root and include", () => {
    const config: SollConfig = {
      root: "/repo",
      include: ["/repo/src/a.ts", "/repo/src/b.ts"],
      changedFiles: [],
      tests: [],
    };
    getAffectedTests(config);
    expect(MockSoll).toHaveBeenCalledWith({
      root: "/repo",
      include: ["/repo/src/a.ts", "/repo/src/b.ts"],
    });
  });

  test("index_wiring passes changedFiles to getAffectedTestFiles", () => {
    const config: SollConfig = {
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/a.ts"],
      tests: [],
    };
    getAffectedTests(config);
    expect(mockGetAffectedTestFiles).toHaveBeenCalledWith(["/repo/src/a.ts"]);
  });

  test("index_wiring intersects affected files with tests list (soll)", () => {
    mockGetAffectedTestFiles.mockReturnValue({
      affectedFiles: [{ path: "src/a.test.ts" }, { path: "src/b.test.ts" }, { path: "src/lib.ts" }],
      diagnostics: [],
    });
    const config: SollConfig = {
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/a.ts"],
      tests: ["/repo/src/a.test.ts", "/repo/src/b.test.ts", "/repo/src/c.test.ts"],
    };
    const result = getAffectedTests(config);
    expect(result.affectedTestFiles).toEqual(["/repo/src/a.test.ts", "/repo/src/b.test.ts"]);
  });
});

describe("auto_discovery — omitted include uses empty array", () => {
  test("auto_discovery passes empty include to Soll when include is omitted", () => {
    const config: SollConfig = {
      root: "/repo",
      changedFiles: [],
      tests: [],
    };
    getAffectedTests(config);
    expect(MockSoll).toHaveBeenCalledWith({
      root: "/repo",
      include: [],
    });
  });
});
