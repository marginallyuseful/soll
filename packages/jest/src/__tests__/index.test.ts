// Mock must be hoisted before the import — Jest hoists jest.mock() calls.
const mockGetAffectedFiles = jest.fn((): {
  affectedFiles: { path: string }[];
  diagnostics: unknown[];
} => ({
  affectedFiles: [],
  diagnostics: [],
}));
const mockGetFiles = jest.fn((): string[] => []);
const mockGraph = { fileCount: 0, edgeCount: 0, diagnostics: [] as unknown[] };

jest.mock("@file-scopr/native", () => ({
  FileScope: jest.fn().mockImplementation(() => ({
    graph: mockGraph,
    getAffectedFiles: mockGetAffectedFiles,
    getFiles: mockGetFiles,
  })),
}));

import { getAffectedTests, FileScoprConfig, AffectedTestResult } from "-/packages/jest/src/index.ts";

// eslint-disable-next-line @typescript-eslint/no-require-imports
const native = require("@file-scopr/native") as {
  FileScope: jest.Mock;
};

beforeEach(() => {
  jest.clearAllMocks();
  mockGraph.fileCount = 0;
  mockGraph.edgeCount = 0;
  mockGraph.diagnostics = [];
  mockGetAffectedFiles.mockReturnValue({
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
    const config: FileScoprConfig = {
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
    const config: FileScoprConfig = {
      root: "/tmp",
      include: [],
      changedFiles: [],
      tests: ["/tmp/a.test.ts", "/tmp/b.test.ts", "/tmp/c.test.ts"],
    };
    const result = getAffectedTests(config);
    expect(result.affectedTestFiles).toEqual([]);
  });

  test("jest_scaffold returns empty affectedTestFiles with empty tests list", () => {
    const config: FileScoprConfig = {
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
  test("index_wiring constructs FileScope with root and include", () => {
    const config: FileScoprConfig = {
      root: "/repo",
      include: ["/repo/src/a.ts", "/repo/src/b.ts"],
      changedFiles: [],
      tests: [],
    };
    getAffectedTests(config);
    expect(native.FileScope).toHaveBeenCalledWith({
      root: "/repo",
      include: ["/repo/src/a.ts", "/repo/src/b.ts"],
    });
  });

  test("index_wiring passes changedFiles to getAffectedFiles", () => {
    const config: FileScoprConfig = {
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/a.ts"],
      tests: [],
    };
    getAffectedTests(config);
    expect(mockGetAffectedFiles).toHaveBeenCalledWith(["/repo/src/a.ts"]);
  });

  test("index_wiring intersects affected files with tests list", () => {
    mockGetAffectedFiles.mockReturnValue({
      affectedFiles: [
        { path: "src/a.test.ts" },
        { path: "src/b.test.ts" },
        { path: "src/lib.ts" },
      ],
      diagnostics: [],
    });
    const config: FileScoprConfig = {
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/a.ts"],
      tests: ["/repo/src/a.test.ts", "/repo/src/b.test.ts", "/repo/src/c.test.ts"],
    };
    const result = getAffectedTests(config);
    expect(result.affectedTestFiles).toEqual([
      "/repo/src/a.test.ts",
      "/repo/src/b.test.ts",
    ]);
  });
});

describe("auto_discovery — omitted include uses empty array", () => {
  test("auto_discovery passes empty include to FileScope when include is omitted", () => {
    const config: FileScoprConfig = {
      root: "/repo",
      changedFiles: [],
      tests: [],
    };
    getAffectedTests(config);
    expect(native.FileScope).toHaveBeenCalledWith({
      root: "/repo",
      include: [],
    });
  });
});
