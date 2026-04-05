/**
 * @file-scopr/jest — Jest integration for file-scopr.
 *
 * Scopes Jest test runs to only the test files affected by a given set of
 * changed files, using the file-scopr import graph.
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
   * All known test file paths (absolute).
   * The affected set is intersected with this list to determine which tests to run.
   */
  tests: string[];
}

/** The result of computing affected tests for a set of changed files. */
export interface AffectedTestResult {
  /**
   * A regex pattern for `--testPathPattern` containing all affected test files.
   * Empty string if no test files are affected.
   */
  testPathPattern: string;
  /** Absolute paths of all affected test files. */
  affectedTestFiles: string[];
  /** Number of test files that were skipped (not affected). */
  skipped: number;
}

/**
 * Computes the set of Jest tests affected by a list of changed files.
 *
 * Builds an import graph from the files in `config.include`, computes the
 * transitive affected set from `config.changedFiles`, and intersects the
 * result with `config.tests` to determine which test files to run.
 *
 * @example
 * ```ts
 * const result = getAffectedTests({
 *   root: process.cwd(),
 *   include: await glob('**\/*.ts'),
 *   changedFiles: ['src/logger.ts'],
 *   tests: ['src/logger.test.ts', 'src/app.test.ts'],
 * });
 * // → { testPathPattern: 'logger.test.ts', affectedTestFiles: [...], skipped: 1 }
 * ```
 */
export function getAffectedTests(config: FileScoprConfig): AffectedTestResult {
  const path = require("path");
  const { buildTestPathPattern } = require("./file-granularity");
  const { FileScope } = require("@file-scopr/native");

  const include = config.include ?? [];
  const tests = config.tests ?? [];

  // Build the import graph via the native addon.
  const scope = new FileScope({ root: config.root, include });

  // Compute the affected set from changed files.
  const result = scope.getAffectedFiles(config.changedFiles);
  const affectedPaths = new Set(
    result.affectedFiles.map((f: { path: string }) =>
      path.resolve(config.root, f.path)
    )
  );

  // Intersect affected files with the known test file list.
  const affectedTestFiles = tests.filter((t: string) => affectedPaths.has(t));
  const testPathPattern = buildTestPathPattern(affectedTestFiles);
  const skipped = tests.length - affectedTestFiles.length;

  return { testPathPattern, affectedTestFiles, skipped };
}
