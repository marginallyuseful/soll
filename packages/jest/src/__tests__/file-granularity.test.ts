import { buildTestPathPattern } from "../file-granularity";

// These tests verify the pure logic of file-granularity mode:
// path → pattern escaping and edge cases.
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
