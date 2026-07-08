/**
 * Tests for flip-set computation.
 *
 * These tests validate the core logic that determines which test results
 * count as "true failures" for soundness validation. The flip rule is
 * trust-critical: an overly loose definition would manufacture false
 * soundness violations, while an overly strict one would hide real bugs.
 */

import { describe, expect, test } from "bun:test";
import { computeFlips } from "../flip.ts";
import type { TestResult } from "../types.ts";

describe("computeFlips", () => {
  test("pass->fail is a flip", () => {
    const base: TestResult[] = [{ id: "test1", status: "pass" }];
    const head: TestResult[] = [{ id: "test1", status: "fail" }];
    expect(computeFlips(base, head)).toEqual(["test1"]);
  });

  test("fail->pass is a flip", () => {
    const base: TestResult[] = [{ id: "test2", status: "fail" }];
    const head: TestResult[] = [{ id: "test2", status: "pass" }];
    expect(computeFlips(base, head)).toEqual(["test2"]);
  });

  test("unchanged pass is not a flip", () => {
    const base: TestResult[] = [{ id: "test3", status: "pass" }];
    const head: TestResult[] = [{ id: "test3", status: "pass" }];
    expect(computeFlips(base, head)).toEqual([]);
  });

  test("unchanged fail is not a flip", () => {
    const base: TestResult[] = [{ id: "test4", status: "fail" }];
    const head: TestResult[] = [{ id: "test4", status: "fail" }];
    expect(computeFlips(base, head)).toEqual([]);
  });

  test("skip->skip is not a flip", () => {
    const base: TestResult[] = [{ id: "test5", status: "skip" }];
    const head: TestResult[] = [{ id: "test5", status: "skip" }];
    expect(computeFlips(base, head)).toEqual([]);
  });

  test("pass->skip is not a flip", () => {
    const base: TestResult[] = [{ id: "test6", status: "pass" }];
    const head: TestResult[] = [{ id: "test6", status: "skip" }];
    expect(computeFlips(base, head)).toEqual([]);
  });

  test("fail->skip is not a flip", () => {
    const base: TestResult[] = [{ id: "test7", status: "fail" }];
    const head: TestResult[] = [{ id: "test7", status: "skip" }];
    expect(computeFlips(base, head)).toEqual([]);
  });

  test("skip->fail is a flip", () => {
    const base: TestResult[] = [{ id: "test8", status: "skip" }];
    const head: TestResult[] = [{ id: "test8", status: "fail" }];
    expect(computeFlips(base, head)).toEqual(["test8"]);
  });

  test("skip->pass is not a flip", () => {
    const base: TestResult[] = [{ id: "test9", status: "skip" }];
    const head: TestResult[] = [{ id: "test9", status: "pass" }];
    expect(computeFlips(base, head)).toEqual([]);
  });

  test("head-only fail is a flip (newly added failing test)", () => {
    const base: TestResult[] = [];
    const head: TestResult[] = [{ id: "newTest", status: "fail" }];
    expect(computeFlips(base, head)).toEqual(["newTest"]);
  });

  test("head-only pass is not a flip (newly added passing test)", () => {
    const base: TestResult[] = [];
    const head: TestResult[] = [{ id: "newPass", status: "pass" }];
    expect(computeFlips(base, head)).toEqual([]);
  });

  test("head-only skip is not a flip", () => {
    const base: TestResult[] = [];
    const head: TestResult[] = [{ id: "newSkip", status: "skip" }];
    expect(computeFlips(base, head)).toEqual([]);
  });

  test("base-only test is not a flip (test removed in head)", () => {
    const base: TestResult[] = [{ id: "removed", status: "fail" }];
    const head: TestResult[] = [];
    expect(computeFlips(base, head)).toEqual([]);
  });

  test("returns sorted and deduped ids", () => {
    const base: TestResult[] = [
      { id: "testZ", status: "pass" },
      { id: "testA", status: "pass" },
      { id: "testM", status: "fail" },
    ];
    const head: TestResult[] = [
      { id: "testZ", status: "fail" },
      { id: "testA", status: "fail" },
      { id: "testM", status: "pass" },
    ];
    expect(computeFlips(base, head)).toEqual(["testA", "testM", "testZ"]);
  });

  test("handles duplicate ids in input (last wins)", () => {
    const base: TestResult[] = [
      { id: "dup", status: "pass" },
      { id: "dup", status: "fail" },
    ];
    const head: TestResult[] = [
      { id: "dup", status: "fail" },
      { id: "dup", status: "pass" },
    ];
    // Last base is fail, last head is pass -> fail->pass flip
    expect(computeFlips(base, head)).toEqual(["dup"]);
  });

  test("mixed scenario with multiple flip types", () => {
    const base: TestResult[] = [
      { id: "a", status: "pass" },
      { id: "b", status: "fail" },
      { id: "c", status: "pass" },
      { id: "d", status: "skip" },
      { id: "e", status: "fail" },
    ];
    const head: TestResult[] = [
      { id: "a", status: "fail" }, // pass->fail: flip
      { id: "b", status: "pass" }, // fail->pass: flip
      { id: "c", status: "pass" }, // no change: not a flip
      { id: "d", status: "skip" }, // skip->skip: not a flip
      { id: "e", status: "skip" }, // fail->skip: not a flip
      { id: "f", status: "fail" }, // new fail: flip
      { id: "g", status: "pass" }, // new pass: not a flip
    ];
    expect(computeFlips(base, head)).toEqual(["a", "b", "f"]);
  });

  test("empty base and head returns empty", () => {
    expect(computeFlips([], [])).toEqual([]);
  });
});
