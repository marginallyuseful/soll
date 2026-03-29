/**
 * Symbol-granularity mode: scope Jest runs to specific test cases.
 *
 * Pure logic module — no napi dependency. Given a list of affected test
 * cases (from the napi `getAffectedTestCases` function), builds Jest
 * `--testPathPattern` and `--testNamePattern` regex filters.
 */
import type { AffectedTestResult } from "./index";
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
export declare function buildTestNamePattern(testNames: string[]): string;
/**
 * Computes an `AffectedTestResult` in symbol-granularity mode.
 *
 * Deduplicates file paths from the test cases, builds both path and name
 * patterns, and counts skipped test files.
 */
export declare function computeSymbolGranularityResult(input: SymbolGranularityInput): AffectedTestResult;
//# sourceMappingURL=symbol-granularity.d.ts.map