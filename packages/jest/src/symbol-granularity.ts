/**
 * Symbol-granularity mode: scope Jest runs to specific test cases.
 *
 * Pure logic module — no napi dependency. Given a list of affected test
 * cases (from the napi `getAffectedTestCases` function), builds Jest
 * `--testPathPattern` and `--testNamePattern` regex filters.
 */

import type { AffectedTestCase, AffectedTestResult } from "./index";
import { buildTestPathPattern } from "./file-granularity";

/** An affected test case as provided by the napi layer or tests. */
export interface AffectedTestCaseInput {
  /** Path to the test file. */
  file: string;
  /** The test case name. */
  name: string;
  /** The kind of test block (`'describe'`, `'it'`, or `'test'`). */
  kind: string;
  /** Symbols from affected files that this test case uses. */
  symbols: string[];
}

/** Input for computing a symbol-granularity affected result. */
export interface SymbolGranularityInput {
  /** Affected test cases from the napi layer. */
  affectedTestCases: AffectedTestCaseInput[];
  /** Total number of test files in the graph (for computing `skipped`). */
  totalTestFileCount: number;
}

/**
 * Builds a Jest `--testNamePattern` regex from a list of test case names.
 *
 * Returns `'$^'` when the list is empty.
 * Special regex characters in names are escaped.
 */
export function buildTestNamePattern(testNames: string[]): string {
  if (testNames.length === 0) {
    return "$^";
  }
  return testNames.map(escapeRegex).join("|");
}

function escapeRegex(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Computes an `AffectedTestResult` in symbol-granularity mode.
 *
 * Deduplicates file paths from the test cases, builds both path and name
 * patterns, and counts skipped test files.
 */
export function computeSymbolGranularityResult(
  input: SymbolGranularityInput
): AffectedTestResult {
  const { affectedTestCases, totalTestFileCount } = input;

  // Deduplicate file paths.
  const affectedTestFiles = [
    ...new Set(affectedTestCases.map((tc) => tc.file)),
  ];

  const testPathPattern = buildTestPathPattern(affectedTestFiles);
  const testNamePattern = buildTestNamePattern(
    affectedTestCases.map((tc) => tc.name)
  );
  const skipped = totalTestFileCount - affectedTestFiles.length;

  const affectedTestCasesOut: AffectedTestCase[] = affectedTestCases.map(
    (tc) => ({
      file: tc.file,
      name: tc.name,
      kind: tc.kind,
      symbols: tc.symbols,
    })
  );

  return {
    testPathPattern,
    testNamePattern,
    affectedTestFiles,
    affectedTestCases: affectedTestCasesOut,
    skipped,
  };
}
