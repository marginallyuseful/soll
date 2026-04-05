/**
 * @file-scopr/jest — Jest integration for file-scopr.
 *
 * Scopes Jest test runs to only the test files (and optionally test cases)
 * affected by a given set of changed files, using the file-scopr import graph.
 */

/** Configuration for the file-scopr Jest integration. */
export interface FileScoprConfig {
  /** Git repository root directory (absolute path). */
  root: string;
  /**
   * List of source files to include in the import graph.
   * When omitted or empty, the native addon auto-discovers files via git.
   */
  include?: string[];
  /** Files that have changed (absolute paths or git-root-relative). */
  changedFiles: string[];
  /**
   * Glob pattern for identifying test files.
   * Defaults to `**\/*.{test,spec}.ts`.
   */
  testPattern?: string;
  /**
   * Granularity of test selection.
   * - `'file'`: run entire affected test files (default).
   * - `'symbol'`: run only the specific test cases that use affected symbols.
   */
  granularity?: "file" | "symbol";
}

/** A single affected test case at symbol granularity. */
export interface AffectedTestCase {
  /** Path to the test file containing this test case. */
  file: string;
  /** The test name (e.g. the string passed to `it()` or `test()`). */
  name: string;
  /** The kind of test block: `'describe'`, `'it'`, or `'test'`. */
  kind: string;
  /** Symbols from affected files that this test case uses. */
  symbols: string[];
}

/** The result of computing affected tests for a set of changed files. */
export interface AffectedTestResult {
  /**
   * A regex pattern for `--testPathPattern` containing all affected test files.
   * Empty string if no test files are affected.
   */
  testPathPattern: string;
  /**
   * A regex pattern for `--testNamePattern` containing affected test case names.
   * Only set when `granularity === 'symbol'`.
   */
  testNamePattern?: string;
  /** Absolute paths of all affected test files. */
  affectedTestFiles: string[];
  /** Affected test cases at symbol granularity. Only set when `granularity === 'symbol'`. */
  affectedTestCases?: AffectedTestCase[];
  /** Number of test files that were skipped (not affected). */
  skipped: number;
}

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
export function getAffectedTests(config: FileScoprConfig): AffectedTestResult {
  const path = require("path");
  const { computeAffectedFileResult } = require("./file-granularity");
  const { computeSymbolGranularityResult } = require("./symbol-granularity");
  const { FileScope } = require("@file-scopr/native");

  const include = config.include ?? [];

  // Build the import graph via the native addon.
  const scope = new FileScope({
    root: config.root,
    include,
    testPattern: config.testPattern,
  });
  const graphResult = scope.graph;

  // Compute totalTestFileCount: use include-based regex filter when include
  // is provided and non-empty, otherwise use the graph's testFileCount.
  let totalTestFileCount: number;
  if (include.length > 0) {
    const testFileRegex = config.testPattern
      ? new RegExp(config.testPattern)
      : /\.(test|spec)\.[jt]sx?$/;
    totalTestFileCount = include.filter((f) => testFileRegex.test(f)).length;
  } else {
    totalTestFileCount = graphResult.testFileCount;
  }

  if (config.granularity === "symbol") {
    const cases = scope.getAffectedTestCases(config.changedFiles);
    const affectedTestCases = cases.map(
      (tc: { filePath: string; testName: string; kind: string; affectedSymbols: string[] }) => ({
        file: tc.filePath,
        name: tc.testName,
        kind: tc.kind,
        symbols: tc.affectedSymbols,
      })
    );
    return computeSymbolGranularityResult({
      affectedTestCases,
      totalTestFileCount,
    });
  }

  const result = scope.getAffectedTests(config.changedFiles);
  const affectedTestFiles: string[] = result.affectedTestFiles.map(
    (f: { path: string }) => path.resolve(config.root, f.path)
  );

  return computeAffectedFileResult({ affectedTestFiles, totalTestFileCount });
}
