import { Soll } from "-/crates/napi/src/index.ts";
import * as path from "path";

/**
 * @soll/vitest — Vitest integration for soll.
 *
 * Scopes Vitest test runs to only the test files affected by a given set of
 * changed files, using the soll import graph.
 */

/** Configuration for the soll Vitest integration. */
export interface SollConfig {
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
  /** Absolute paths of all affected test files. */
  affectedTestFiles: string[];
}

/**
 * Computes the set of Vitest tests affected by a list of changed files.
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
 * // -> { affectedTestFiles: [...] }
 * ```
 */
export function getAffectedTests(config: SollConfig): AffectedTestResult {
  const include = config.include ?? [];
  const tests = config.tests ?? [];

  // Build the import graph via the native addon.
  const scope = new Soll({ root: config.root, include });

  // Compute the affected set from changed files.
  const result = scope.getAffectedFiles(config.changedFiles, { task: "test" });
  const affectedPaths = new Set(
    result.affectedFiles.map((f: { path: string }) => path.resolve(config.root, f.path)),
  );

  const affectedTestFiles = tests.filter((t: string) => affectedPaths.has(t));
  return { affectedTestFiles };
}
