"use strict";
/**
 * File-granularity mode: scope Jest runs to affected test files.
 *
 * Pure logic module — no napi dependency. Tested independently so that
 * the pattern-building and result-shaping logic can be verified without
 * a built native addon.
 */
Object.defineProperty(exports, "__esModule", { value: true });
exports.buildTestPathPattern = buildTestPathPattern;
exports.computeAffectedFileResult = computeAffectedFileResult;
/**
 * Builds a Jest `--testPathPattern` regex from a list of affected test file paths.
 *
 * Returns `'$^'` (a pattern that matches nothing) when the list is empty,
 * so Jest exits without running any tests.
 *
 * Special regex characters in paths (`.`, `(`, `)`, etc.) are escaped so
 * the pattern matches the literal path string.
 */
function buildTestPathPattern(affectedTestFiles) {
    if (affectedTestFiles.length === 0) {
        return "$^";
    }
    const escaped = affectedTestFiles.map(escapeRegex);
    return escaped.join("|");
}
/**
 * Escapes special regex characters in a string so it matches literally.
 */
function escapeRegex(s) {
    return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}
/**
 * Computes an `AffectedTestResult` in file-granularity mode.
 *
 * Formats the list of affected test files as a `testPathPattern` regex
 * and computes how many test files are being skipped.
 */
function computeAffectedFileResult(input) {
    const { affectedTestFiles, totalTestFileCount } = input;
    const testPathPattern = buildTestPathPattern(affectedTestFiles);
    const skipped = totalTestFileCount - affectedTestFiles.length;
    return {
        testPathPattern,
        affectedTestFiles,
        skipped,
    };
}
//# sourceMappingURL=file-granularity.js.map