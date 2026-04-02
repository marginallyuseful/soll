// Mock must be hoisted before the import — Jest hoists jest.mock() calls.
jest.mock("../native", () => ({
  buildGraph: jest.fn(),
  getAffectedTests: jest.fn(() => ({
    affectedFiles: [],
    affectedTestFiles: [],
    diagnostics: [],
  })),
  getAffectedTestCases: jest.fn(() => []),
}));

import { getAffectedTests, FileScoprConfig, AffectedTestResult } from "../index";

// Pull the mock so individual tests can configure return values.
// eslint-disable-next-line @typescript-eslint/no-require-imports
const native = require("../native") as {
  buildGraph: jest.Mock;
  getAffectedTests: jest.Mock;
  getAffectedTestCases: jest.Mock;
};

beforeEach(() => {
  jest.clearAllMocks();
  // Reset to default "no affected" state before each test.
  native.buildGraph.mockReturnValue({ fileCount: 0, edgeCount: 0, testFileCount: 0, diagnostics: [] });
  native.getAffectedTests.mockReturnValue({
    affectedFiles: [],
    affectedTestFiles: [],
    diagnostics: [],
  });
  native.getAffectedTestCases.mockReturnValue([]);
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
    };
    const result = getAffectedTests(config);

    expect(result).toHaveProperty("testPathPattern");
    expect(result).toHaveProperty("affectedTestFiles");
    expect(result).toHaveProperty("skipped");
    expect(typeof result.testPathPattern).toBe("string");
    expect(Array.isArray(result.affectedTestFiles)).toBe(true);
    expect(typeof result.skipped).toBe("number");
  });

  test("jest_scaffold skipped equals test file count when no files affected", () => {
    const config: FileScoprConfig = {
      root: "/tmp",
      include: ["a.test.ts", "b.test.ts", "c.test.ts"],
      changedFiles: [],
    };
    const result = getAffectedTests(config);
    expect(result.skipped).toBe(3);
  });

  test("jest_scaffold empty testPathPattern when no affected tests", () => {
    const config: FileScoprConfig = {
      root: "/tmp",
      include: [],
      changedFiles: [],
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
      testNamePattern: "my test",
      affectedTestCases: [
        {
          file: "/path/to/foo.test.ts",
          name: "my test",
          kind: "test",
          symbols: ["PLogger"],
        },
      ],
    };

    expect(result.testNamePattern).toBe("my test");
    expect(result.affectedTestCases).toHaveLength(1);
    expect(result.affectedTestCases![0].kind).toBe("test");
  });

  test("jest_scaffold only counts test files for skipped, not all files", () => {
    const config: FileScoprConfig = {
      root: "/tmp",
      include: ["src/a.ts", "src/b.ts", "src/a.test.ts"],
      changedFiles: [],
    };
    const result = getAffectedTests(config);
    // Only a.test.ts matches the test pattern — non-test files don't count
    expect(result.skipped).toBe(1);
  });

  test("jest_scaffold test pattern anchors to end of path", () => {
    const config: FileScoprConfig = {
      root: "/tmp",
      // "a.test.ts.bak" should NOT match the test pattern
      include: ["a.test.ts.bak", "b.test.ts"],
      changedFiles: [],
    };
    const result = getAffectedTests(config);
    expect(result.skipped).toBe(1);
  });

  test("jest_scaffold granularity option is accepted", () => {
    const config: FileScoprConfig = {
      root: "/tmp",
      include: [],
      changedFiles: [],
      granularity: "symbol",
    };
    expect(() => getAffectedTests(config)).not.toThrow();
  });
});

describe("index_wiring — native addon integration", () => {
  test("index_wiring calls buildGraph with root, include, and testPattern", () => {
    const config: FileScoprConfig = {
      root: "/repo",
      include: ["/repo/src/a.ts", "/repo/src/b.ts"],
      changedFiles: [],
      testPattern: "\\.test\\.ts$",
    };
    getAffectedTests(config);
    expect(native.buildGraph).toHaveBeenCalledWith({
      root: "/repo",
      include: ["/repo/src/a.ts", "/repo/src/b.ts"],
      testPattern: "\\.test\\.ts$",
    });
  });

  test("index_wiring passes changedFiles to getAffectedTests", () => {
    const config: FileScoprConfig = {
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/a.ts"],
    };
    getAffectedTests(config);
    expect(native.getAffectedTests).toHaveBeenCalledWith(["/repo/src/a.ts"]);
  });

  test("index_wiring maps native affectedTestFiles.path to result.affectedTestFiles", () => {
    native.getAffectedTests.mockReturnValue({
      affectedFiles: [],
      affectedTestFiles: [
        { path: "/repo/src/a.test.ts", isTestFile: true },
        { path: "/repo/src/b.test.ts", isTestFile: true },
      ],
      diagnostics: [],
    });
    const config: FileScoprConfig = {
      root: "/repo",
      include: ["/repo/src/a.test.ts", "/repo/src/b.test.ts", "/repo/src/c.test.ts"],
      changedFiles: ["/repo/src/a.ts"],
    };
    const result = getAffectedTests(config);
    expect(result.affectedTestFiles).toEqual([
      "/repo/src/a.test.ts",
      "/repo/src/b.test.ts",
    ]);
    expect(result.skipped).toBe(1);
  });

  test("index_wiring uses symbol granularity path when granularity === 'symbol'", () => {
    native.getAffectedTestCases.mockReturnValue([
      {
        filePath: "/repo/src/a.test.ts",
        testName: "formats the output",
        kind: "test",
        affectedSymbols: ["formatOutput"],
      },
    ]);
    const config: FileScoprConfig = {
      root: "/repo",
      include: ["/repo/src/a.test.ts"],
      changedFiles: ["/repo/src/a.ts"],
      granularity: "symbol",
    };
    const result = getAffectedTests(config);
    expect(native.getAffectedTestCases).toHaveBeenCalledWith(["/repo/src/a.ts"]);
    expect(native.getAffectedTests).not.toHaveBeenCalled();
    expect(result.testNamePattern).toBeDefined();
    expect(result.affectedTestCases).toHaveLength(1);
    expect(result.affectedTestCases![0].name).toBe("formats the output");
  });

  test("index_wiring file granularity does not set testNamePattern", () => {
    const config: FileScoprConfig = {
      root: "/repo",
      include: [],
      changedFiles: [],
      granularity: "file",
    };
    const result = getAffectedTests(config);
    expect(result.testNamePattern).toBeUndefined();
    expect(result.affectedTestCases).toBeUndefined();
  });
});

describe("auto_discovery — omitted include uses testFileCount from graph", () => {
  test("auto_discovery passes empty include to buildGraph when include is omitted", () => {
    native.buildGraph.mockReturnValue({ fileCount: 10, edgeCount: 5, testFileCount: 3, diagnostics: [] });
    const config: FileScoprConfig = {
      root: "/repo",
      changedFiles: [],
    };
    getAffectedTests(config);
    expect(native.buildGraph).toHaveBeenCalledWith({
      root: "/repo",
      include: [],
      testPattern: undefined,
    });
  });

  test("auto_discovery uses graphResult.testFileCount for skipped when include is omitted", () => {
    native.buildGraph.mockReturnValue({ fileCount: 10, edgeCount: 5, testFileCount: 4, diagnostics: [] });
    native.getAffectedTests.mockReturnValue({
      affectedFiles: [],
      affectedTestFiles: [
        { path: "/repo/src/a.test.ts", isTestFile: true },
      ],
      diagnostics: [],
    });
    const config: FileScoprConfig = {
      root: "/repo",
      changedFiles: ["/repo/src/a.ts"],
    };
    const result = getAffectedTests(config);
    // 4 test files from graph - 1 affected = 3 skipped
    expect(result.skipped).toBe(3);
  });

  test("auto_discovery uses graphResult.testFileCount for skipped with symbol granularity", () => {
    native.buildGraph.mockReturnValue({ fileCount: 10, edgeCount: 5, testFileCount: 5, diagnostics: [] });
    native.getAffectedTestCases.mockReturnValue([
      {
        filePath: "/repo/src/a.test.ts",
        testName: "does something",
        kind: "test",
        affectedSymbols: ["doSomething"],
      },
    ]);
    const config: FileScoprConfig = {
      root: "/repo",
      changedFiles: ["/repo/src/a.ts"],
      granularity: "symbol",
    };
    const result = getAffectedTests(config);
    // testFileCount from graph is used for totalTestFileCount
    expect(result.skipped).toBe(4); // 5 - 1 affected test file
  });

  test("auto_discovery still uses include-based count when include is provided", () => {
    native.buildGraph.mockReturnValue({ fileCount: 10, edgeCount: 5, testFileCount: 99, diagnostics: [] });
    const config: FileScoprConfig = {
      root: "/repo",
      include: ["a.test.ts", "b.test.ts"],
      changedFiles: [],
    };
    const result = getAffectedTests(config);
    // Uses include-based count (2 test files), not graphResult.testFileCount (99)
    expect(result.skipped).toBe(2);
  });

  test("auto_discovery include as empty array uses graphResult.testFileCount", () => {
    native.buildGraph.mockReturnValue({ fileCount: 10, edgeCount: 5, testFileCount: 7, diagnostics: [] });
    const config: FileScoprConfig = {
      root: "/repo",
      include: [],
      changedFiles: [],
    };
    const result = getAffectedTests(config);
    // Empty include => auto-discovery => use graphResult.testFileCount
    expect(result.skipped).toBe(7);
  });
});
