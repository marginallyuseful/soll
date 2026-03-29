/**
 * File-granularity mode: scope Jest runs to affected test files.
 *
 * Pure logic module — no napi dependency. Tested independently so that
 * the pattern-building and result-shaping logic can be verified without
 * a built native addon.
 */
import type { AffectedTestResult } from "./index";
/**
 * Builds a Jest `--testPathPattern` regex from a list of affected test file paths.
 *
 * Returns `'$^'` (a pattern that matches nothing) when the list is empty,
 * so Jest exits without running any tests.
 *
 * Special regex characters in paths (`.`, `(`, `)`, etc.) are escaped so
 * the pattern matches the literal path string.
 */
export declare function buildTestPathPattern(affectedTestFiles: string[]): string;
/** Input for computing a file-granularity affected result. */
export interface FileGranularityInput {
    /** Paths of affected test files. */
    affectedTestFiles: string[];
    /** Total number of test files in the graph (for computing `skipped`). */
    totalTestFileCount: number;
}
/**
 * Computes an `AffectedTestResult` in file-granularity mode.
 *
 * Formats the list of affected test files as a `testPathPattern` regex
 * and computes how many test files are being skipped.
 */
export declare function computeAffectedFileResult(input: FileGranularityInput): AffectedTestResult;
//# sourceMappingURL=file-granularity.d.ts.map