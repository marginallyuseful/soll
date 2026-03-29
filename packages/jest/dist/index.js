"use strict";
/**
 * @file-scopr/jest — Jest integration for file-scopr.
 *
 * Scopes Jest test runs to only the test files (and optionally test cases)
 * affected by a given set of changed files, using the file-scopr import graph.
 */
Object.defineProperty(exports, "__esModule", { value: true });
exports.getAffectedTests = getAffectedTests;
/**
 * Computes the set of Jest tests affected by a list of changed files.
 *
 * Builds (or reuses) an import graph from the files in `config.include`,
 * computes the transitive affected set from `config.changedFiles`, and
 * returns Jest-compatible filter patterns.
 *
 * @example
 * ```ts
 * const result = getAffectedTests({
 *   root: process.cwd(),
 *   include: await glob('**\/*.ts'),
 *   changedFiles: ['src/logger.ts'],
 * });
 * // → { testPathPattern: 'logger.test.ts|...', affectedTestFiles: [...], skipped: 42 }
 * ```
 */
function getAffectedTests(config) {
    const { computeAffectedFileResult } = require("./file-granularity");
    // Count test files in include list for computing `skipped`.
    const testFileRegex = config.testPattern
        ? new RegExp(config.testPattern)
        : /\.(test|spec)\.[jt]sx?$/;
    const totalTestFileCount = config.include.filter((f) => testFileRegex.test(f)).length;
    // TODO(NAPI-007): load native addon and compute real affected set.
    // For now, return a result driven by the pure file-granularity module.
    const affectedTestFiles = [];
    return computeAffectedFileResult({ affectedTestFiles, totalTestFileCount });
}
//# sourceMappingURL=index.js.map