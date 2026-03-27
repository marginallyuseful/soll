import { buildTestPathPattern, computeAffectedFileResult } from "../file-granularity";

// These tests verify the pure logic of file-granularity mode:
// path → pattern escaping, result shaping, edge cases.
// The napi layer is not invoked — we test against plain data.

describe("file_granularity — buildTestPathPattern", () => {
  test("file_granularity empty list returns never-matching pattern", () => {
    expect(buildTestPathPattern([])).toBe("$^");
  });

  test("file_granularity single file returns escaped path", () => {
    const pattern = buildTestPathPattern(["src/app.test.ts"]);
    // Dots are escaped in the pattern
    expect(pattern).toContain("app\\.test\\.ts");
  });

  test("file_granularity multiple files joined with pipe", () => {
    const pattern = buildTestPathPattern([
      "src/a.test.ts",
      "src/b.test.ts",
    ]);
    expect(pattern).toContain("|");
    expect(pattern).toContain("a\\.test\\.ts");
    expect(pattern).toContain("b\\.test\\.ts");
  });

  test("file_granularity special regex chars are escaped", () => {
    // Dots in paths should be escaped so they match literally
    const pattern = buildTestPathPattern(["src/app.test.ts"]);
    expect(pattern).toContain("\\.");
  });

  test("file_granularity paths are wrapped for exact matching", () => {
    const pattern = buildTestPathPattern(["src/foo.test.ts"]);
    // Pattern should allow Jest to match the file path
    expect(new RegExp(pattern).test("src/foo.test.ts")).toBe(true);
  });

  test("file_granularity pattern does not match unrelated files", () => {
    const pattern = buildTestPathPattern(["src/foo.test.ts"]);
    expect(new RegExp(pattern).test("src/bar.test.ts")).toBe(false);
  });
});

describe("file_granularity — computeAffectedFileResult", () => {
  test("file_granularity result has correct shape", () => {
    const result = computeAffectedFileResult({
      affectedTestFiles: ["a.test.ts", "b.test.ts"],
      totalTestFileCount: 10,
    });

    expect(result).toHaveProperty("testPathPattern");
    expect(result).toHaveProperty("affectedTestFiles");
    expect(result).toHaveProperty("skipped");
    expect(Array.isArray(result.affectedTestFiles)).toBe(true);
  });

  test("file_granularity skipped = total - affected", () => {
    const result = computeAffectedFileResult({
      affectedTestFiles: ["a.test.ts", "b.test.ts"],
      totalTestFileCount: 10,
    });
    expect(result.skipped).toBe(8);
  });

  test("file_granularity no affected = skip all", () => {
    const result = computeAffectedFileResult({
      affectedTestFiles: [],
      totalTestFileCount: 5,
    });
    expect(result.skipped).toBe(5);
    expect(result.testPathPattern).toBe("$^");
    expect(result.affectedTestFiles).toEqual([]);
  });

  test("file_granularity all affected = skip none", () => {
    const result = computeAffectedFileResult({
      affectedTestFiles: ["a.test.ts", "b.test.ts"],
      totalTestFileCount: 2,
    });
    expect(result.skipped).toBe(0);
  });

  test("file_granularity affectedTestFiles passed through", () => {
    const files = ["x/a.test.ts", "y/b.test.ts"];
    const result = computeAffectedFileResult({
      affectedTestFiles: files,
      totalTestFileCount: 10,
    });
    expect(result.affectedTestFiles).toEqual(files);
  });
});
