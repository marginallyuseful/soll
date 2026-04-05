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

import { getAffectedTests, FileScoprConfig, AffectedTestResult } from "../index";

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

    expect(result).toHaveProperty("testPathPattern");
    expect(result).toHaveProperty("affectedTestFiles");
    expect(result).toHaveProperty("skipped");
    expect(typeof result.testPathPattern).toBe("string");
    expect(Array.isArray(result.affectedTestFiles)).toBe(true);
    expect(typeof result.skipped).toBe("number");
  });

  test("jest_scaffold skipped equals test count when no files affected", () => {
    const config: FileScoprConfig = {
      root: "/tmp",
      include: [],
      changedFiles: [],
      tests: ["/tmp/a.test.ts", "/tmp/b.test.ts", "/tmp/c.test.ts"],
    };
    const result = getAffectedTests(config);
    expect(result.skipped).toBe(3);
  });

  test("jest_scaffold empty testPathPattern when no affected tests", () => {
    const config: FileScoprConfig = {
      root: "/tmp",
      include: [],
      changedFiles: [],
      tests: [],
    };
    const result = getAffectedTests(config);
    expect(result.testPathPattern).toBe("$^");
    expect(result.affectedTestFiles).toEqual([]);
  });

  test("jest_scaffold optional fields have correct types when present", () => {
    const result: AffectedTestResult = {
      testPathPattern: "foo.test.ts",
      affectedTestFiles: ["/path/to/foo.test.ts"],
      skipped: 5,
    };

    expect(typeof result.testPathPattern).toBe("string");
    expect(result.affectedTestFiles).toHaveLength(1);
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
    expect(result.skipped).toBe(1);
  });

  test("index_wiring skipped is tests.length minus affected test files", () => {
    mockGetAffectedFiles.mockReturnValue({
      affectedFiles: [{ path: "src/a.test.ts" }],
      diagnostics: [],
    });
    const config: FileScoprConfig = {
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/a.ts"],
      tests: ["/repo/src/a.test.ts", "/repo/src/b.test.ts", "/repo/src/c.test.ts"],
    };
    const result = getAffectedTests(config);
    // 3 tests - 1 affected = 2 skipped
    expect(result.skipped).toBe(2);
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
