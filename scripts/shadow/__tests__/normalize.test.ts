import { describe, test, expect } from "bun:test";
import { normalizeFlipIds } from "../replay.ts";

describe("normalizeFlipIds", () => {
  test("keeps exact matches as-is", () => {
    const flips = [
      "packages/tests/server/methodOverride.test.ts",
      "packages/tests/client/app.test.ts",
    ];
    const testFiles = [
      "packages/tests/server/methodOverride.test.ts",
      "packages/tests/client/app.test.ts",
      "packages/tests/utils/helper.test.ts",
    ];

    const normalized = normalizeFlipIds(flips, testFiles);

    expect(normalized).toEqual([
      "packages/tests/client/app.test.ts",
      "packages/tests/server/methodOverride.test.ts",
    ]);
  });

  test("maps package-relative id to unique repo-relative testFile", () => {
    const flips = ["server/methodOverride.test.ts"];
    const testFiles = [
      "packages/tests/server/methodOverride.test.ts",
      "packages/tests/client/app.test.ts",
    ];

    const normalized = normalizeFlipIds(flips, testFiles);

    expect(normalized).toEqual(["packages/tests/server/methodOverride.test.ts"]);
  });

  test("throws when suffix is ambiguous (multiple matches)", () => {
    const flips = ["foo.test.ts"];
    const testFiles = ["packages/a/foo.test.ts", "packages/b/foo.test.ts"];

    expect(() => normalizeFlipIds(flips, testFiles)).toThrow(/ambiguous.*foo\.test\.ts/i);
  });

  test("keeps unmapped id unchanged when no suffix match", () => {
    const flips = ["nonexistent.test.ts"];
    const testFiles = [
      "packages/tests/server/methodOverride.test.ts",
      "packages/tests/client/app.test.ts",
    ];

    const normalized = normalizeFlipIds(flips, testFiles);

    expect(normalized).toEqual(["nonexistent.test.ts"]);
  });

  test("returns sorted and deduped ids", () => {
    const flips = [
      "server/methodOverride.test.ts",
      "packages/tests/client/app.test.ts",
      "server/methodOverride.test.ts",
      "client/app.test.ts",
    ];
    const testFiles = [
      "packages/tests/server/methodOverride.test.ts",
      "packages/tests/client/app.test.ts",
    ];

    const normalized = normalizeFlipIds(flips, testFiles);

    expect(normalized).toEqual([
      "packages/tests/client/app.test.ts",
      "packages/tests/server/methodOverride.test.ts",
    ]);
  });

  test("handles empty inputs", () => {
    expect(normalizeFlipIds([], [])).toEqual([]);
    expect(normalizeFlipIds([], ["packages/tests/foo.test.ts"])).toEqual([]);
    expect(normalizeFlipIds(["foo.test.ts"], [])).toEqual(["foo.test.ts"]);
  });
});
