/**
 * Assertion helpers for OSS integration test scenarios.
 *
 * Each helper throws a descriptive error on failure so Jest shows a clear
 * message about which scenario constraint was violated.
 */

import type { AffectedTestResult } from "../../index";

/**
 * Asserts that every path in `expected` appears in `actual`.
 *
 * Use this to verify that specific test files that must run are included
 * in the affected set.
 */
export function assertContainsAll(actual: string[], expected: string[]): void {
  for (const e of expected) {
    if (!actual.includes(e)) {
      throw new Error(
        `Expected affected set to contain:\n  ${e}\n\nActual affected set (${actual.length} files):\n${actual.map((f) => `  ${f}`).join("\n")}`
      );
    }
  }
}

/**
 * Asserts that none of the paths in `excluded` appear in `actual`.
 *
 * Use this to verify that unrelated test files are not incorrectly included
 * in the affected set (false positives from over-expansion).
 */
export function assertExcludesAll(actual: string[], excluded: string[]): void {
  for (const e of excluded) {
    if (actual.includes(e)) {
      throw new Error(
        `Expected affected set NOT to contain:\n  ${e}\n\nActual affected set (${actual.length} files):\n${actual.map((f) => `  ${f}`).join("\n")}`
      );
    }
  }
}

/**
 * Asserts that the fraction of affected test files is within the expected limit.
 *
 * Fraction = result.affectedTestFiles.length / total.
 *
 * Use this to verify that a change doesn't unexpectedly expand to the entire
 * test suite, or that a wide change does reach a minimum threshold.
 */
export function assertAffectedFraction(
  result: AffectedTestResult,
  maxFraction: number,
  total: number
): void {
  const affected = result.affectedTestFiles.length;
  const fraction = total > 0 ? affected / total : 0;
  if (fraction > maxFraction) {
    throw new Error(
      `Affected fraction ${fraction.toFixed(3)} exceeds maximum ${maxFraction.toFixed(3)} ` +
        `(${affected} / ${total} test files affected)`
    );
  }
}

/**
 * Asserts that at least `min` test files were skipped by the affected-set filter.
 *
 * Use this as a proxy for pruning efficiency: a good scoped run should skip
 * most of the test suite.
 */
export function assertMinSkipped(result: AffectedTestResult, min: number): void {
  if (result.skipped < min) {
    throw new Error(
      `Expected at least ${min} test files to be skipped, but only ${result.skipped} were skipped.\n` +
        `Affected test files: ${result.affectedTestFiles.length}`
    );
  }
}

/**
 * Asserts that the result contains zero affected test files and an empty pattern.
 * Use for SC-Z scenarios (changes that should not trigger any tests).
 */
export function assertEmptyResult(result: AffectedTestResult): void {
  if (result.affectedTestFiles.length > 0) {
    throw new Error(
      `Expected zero affected test files but got ${result.affectedTestFiles.length}:\n` +
        result.affectedTestFiles.map((f) => `  ${f}`).join("\n")
    );
  }
  if (result.testPathPattern !== "$^" && result.testPathPattern !== "") {
    throw new Error(
      `Expected empty testPathPattern ("$^" or "") but got: "${result.testPathPattern}"`
    );
  }
}
