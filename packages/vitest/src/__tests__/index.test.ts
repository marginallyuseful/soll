import { describe, test, expect, vi, beforeEach } from "vitest";

// Mock must be hoisted before the import — vitest hoists vi.mock() calls.
const mockGetAffectedFiles = vi.fn(
  (
    _changedFiles?: string[],
    _options?: { task?: string },
  ): {
    affectedFiles: { path: string }[];
    diagnostics: unknown[];
  } => ({
    affectedFiles: [],
    diagnostics: [],
  }),
);
const mockGetFiles = vi.fn((): string[] => []);
const mockGraph = { fileCount: 0, edgeCount: 0, diagnostics: [] as unknown[] };

vi.mock("-/crates/napi/src/index.ts", () => ({
  Soll: vi.fn().mockImplementation(() => ({
    graph: mockGraph,
    getAffectedFiles: mockGetAffectedFiles,
    getFiles: mockGetFiles,
  })),
}));

const { getAffectedTests } = await import("-/packages/vitest/src/index.ts");
const native = await import("-/crates/napi/src/index.ts");
import type { SollConfig } from "-/packages/vitest/src/index.ts";

beforeEach(() => {
  vi.clearAllMocks();
  mockGraph.fileCount = 0;
  mockGraph.edgeCount = 0;
  mockGraph.diagnostics = [];
  mockGetAffectedFiles.mockReturnValue({
    affectedFiles: [],
    diagnostics: [],
  });
  mockGetFiles.mockReturnValue([]);
});

describe("vitest_scaffold — package exports and types", () => {
  test("vitest_scaffold getAffectedTests is a function", () => {
    expect(typeof getAffectedTests).toBe("function");
  });

  test("vitest_scaffold getAffectedTests returns AffectedTestResult shape", () => {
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

  test("vitest_scaffold returns empty affectedTestFiles when no files affected", () => {
    const config: SollConfig = {
      root: "/tmp",
      include: [],
      changedFiles: [],
      tests: ["/tmp/a.test.ts", "/tmp/b.test.ts", "/tmp/c.test.ts"],
    };
    const result = getAffectedTests(config);
    expect(result.affectedTestFiles).toEqual([]);
  });

  test("vitest_scaffold returns empty affectedTestFiles with empty tests list", () => {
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
    expect(native.Soll).toHaveBeenCalledWith({
      root: "/repo",
      include: ["/repo/src/a.ts", "/repo/src/b.ts"],
    });
  });

  test("index_wiring passes changedFiles to getAffectedFiles", () => {
    const config: SollConfig = {
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/a.ts"],
      tests: [],
    };
    getAffectedTests(config);
    expect(mockGetAffectedFiles).toHaveBeenCalledWith(["/repo/src/a.ts"], expect.anything());
  });

  test("index_wiring selects with the test task", () => {
    const config: SollConfig = {
      root: "/repo",
      include: [],
      changedFiles: ["/repo/src/a.ts"],
      tests: [],
    };
    getAffectedTests(config);
    expect(mockGetAffectedFiles).toHaveBeenCalledWith(["/repo/src/a.ts"], { task: "test" });
  });

  test("index_wiring intersects affected files with tests list (soll)", () => {
    mockGetAffectedFiles.mockReturnValue({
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
    expect(native.Soll).toHaveBeenCalledWith({
      root: "/repo",
      include: [],
    });
  });
});
