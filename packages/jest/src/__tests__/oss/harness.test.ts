/**
 * Unit tests for the OSS test harness infrastructure.
 *
 * These tests do NOT make network calls — they verify the harness
 * logic using only local filesystem checks.
 */

import * as path from "path";
import { CloneManager, OSS_CACHE_DIR, buildNativeAvailable } from "./harness";
import {
  assertContainsAll,
  assertExcludesAll,
  assertAffectedFraction,
  assertMinSkipped,
} from "./assertions";

describe("oss_harness — OSS_CACHE_DIR", () => {
  test("oss_harness OSS_CACHE_DIR ends with .oss-cache", () => {
    expect(OSS_CACHE_DIR).toMatch(/\.oss-cache$/);
  });

  test("oss_harness OSS_CACHE_DIR is an absolute path", () => {
    expect(path.isAbsolute(OSS_CACHE_DIR)).toBe(true);
  });
});

describe("oss_harness — CloneManager.isAvailable", () => {
  test("oss_harness isAvailable returns false for unknown repo name", () => {
    expect(CloneManager.isAvailable("__nonexistent_repo_xyz__")).toBe(false);
  });

  test("oss_harness isAvailable returns false for empty string", () => {
    expect(CloneManager.isAvailable("")).toBe(false);
  });
});

describe("oss_harness — buildNativeAvailable", () => {
  test("oss_harness buildNativeAvailable returns a boolean", () => {
    expect(typeof buildNativeAvailable()).toBe("boolean");
  });
});

describe("oss_harness — assertContainsAll", () => {
  test("oss_harness assertContainsAll passes when all expected items present", () => {
    expect(() =>
      assertContainsAll(["a.ts", "b.ts", "c.ts"], ["a.ts", "b.ts"])
    ).not.toThrow();
  });

  test("oss_harness assertContainsAll throws when an expected item is missing", () => {
    expect(() =>
      assertContainsAll(["a.ts", "b.ts"], ["a.ts", "missing.ts"])
    ).toThrow(/missing\.ts/);
  });

  test("oss_harness assertContainsAll passes with empty expected list", () => {
    expect(() => assertContainsAll(["a.ts"], [])).not.toThrow();
  });
});

describe("oss_harness — assertExcludesAll", () => {
  test("oss_harness assertExcludesAll passes when excluded items are absent", () => {
    expect(() =>
      assertExcludesAll(["a.ts", "b.ts"], ["c.ts", "d.ts"])
    ).not.toThrow();
  });

  test("oss_harness assertExcludesAll throws when an excluded item is present", () => {
    expect(() =>
      assertExcludesAll(["a.ts", "bad.ts"], ["good.ts", "bad.ts"])
    ).toThrow(/bad\.ts/);
  });
});

describe("oss_harness — assertAffectedFraction", () => {
  const makeResult = (affected: number, total: number) => ({
    testPathPattern: "",
    affectedTestFiles: Array(affected).fill("/some/test.ts") as string[],
    skipped: total - affected,
  });

  test("oss_harness assertAffectedFraction passes when fraction is within limit", () => {
    expect(() => assertAffectedFraction(makeResult(2, 10), 0.3, 10)).not.toThrow();
  });

  test("oss_harness assertAffectedFraction throws when fraction exceeds limit", () => {
    expect(() => assertAffectedFraction(makeResult(8, 10), 0.5, 10)).toThrow(/fraction/i);
  });

  test("oss_harness assertAffectedFraction passes at exact boundary", () => {
    expect(() => assertAffectedFraction(makeResult(5, 10), 0.5, 10)).not.toThrow();
  });
});

describe("oss_harness — assertMinSkipped", () => {
  const makeResult = (skipped: number) => ({
    testPathPattern: "",
    affectedTestFiles: [] as string[],
    skipped,
  });

  test("oss_harness assertMinSkipped passes when enough tests are skipped", () => {
    expect(() => assertMinSkipped(makeResult(10), 5)).not.toThrow();
  });

  test("oss_harness assertMinSkipped throws when too few tests are skipped", () => {
    expect(() => assertMinSkipped(makeResult(3), 5)).toThrow(/skipped/i);
  });

  test("oss_harness assertMinSkipped passes at exact boundary", () => {
    expect(() => assertMinSkipped(makeResult(5), 5)).not.toThrow();
  });
});
