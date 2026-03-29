"use strict";
/**
 * Symbol-granularity mode: scope Jest runs to specific test cases.
 *
 * Pure logic module — no napi dependency. Given a list of affected test
 * cases (from the napi `getAffectedTestCases` function), builds Jest
 * `--testPathPattern` and `--testNamePattern` regex filters.
 */
Object.defineProperty(exports, "__esModule", { value: true });
exports.buildTestNamePattern = buildTestNamePattern;
exports.computeSymbolGranularityResult = computeSymbolGranularityResult;
const file_granularity_1 = require("./file-granularity");
/**
 * Builds a Jest `--testNamePattern` regex from a list of test case names.
 *
 * Returns `'$^'` when the list is empty.
 * Special regex characters in names are escaped.
 */
function buildTestNamePattern(testNames) {
    if (testNames.length === 0) {
        return "$^";
    }
    return testNames.map(escapeRegex).join("|");
}
function escapeRegex(s) {
    return s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}
/**
 * Computes an `AffectedTestResult` in symbol-granularity mode.
 *
 * Deduplicates file paths from the test cases, builds both path and name
 * patterns, and counts skipped test files.
 */
function computeSymbolGranularityResult(input) {
    const { affectedTestCases, totalTestFileCount } = input;
    // Deduplicate file paths.
    const affectedTestFiles = [
        ...new Set(affectedTestCases.map((tc) => tc.file)),
    ];
    const testPathPattern = (0, file_granularity_1.buildTestPathPattern)(affectedTestFiles);
    const testNamePattern = buildTestNamePattern(affectedTestCases.map((tc) => tc.name));
    const skipped = totalTestFileCount - affectedTestFiles.length;
    const affectedTestCasesOut = affectedTestCases.map((tc) => ({
        file: tc.file,
        name: tc.name,
        kind: tc.kind,
        symbols: tc.symbols,
    }));
    return {
        testPathPattern,
        testNamePattern,
        affectedTestFiles,
        affectedTestCases: affectedTestCasesOut,
        skipped,
    };
}
//# sourceMappingURL=symbol-granularity.js.map