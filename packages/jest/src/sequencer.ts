/**
 * Custom Jest TestSequencer that filters test suites to only affected files.
 *
 * When configured as `testSequencer` in Jest config (or via the preset),
 * this sequencer uses the soll import graph to determine which tests
 * are affected by the current set of changed files and skips the rest.
 *
 * File discovery is handled automatically by the native addon via git,
 * so no explicit include list is needed.
 */

import type { Test } from "@jest/test-result";
import Sequencer, { type TestSequencerOptions } from "@jest/test-sequencer";
import { getGitRoot, getChangedFiles } from "-/crates/napi/src/index.ts";
import { getAffectedTests } from "-/packages/jest/src/index.ts";

/** Jest TestSequencer that scopes test runs to files affected by git changes. */
class SollSequencer extends Sequencer {
  private readonly passWithNoTests: boolean;
  private readonly isWatchMode: boolean;
  private readonly isWatchAll: boolean;

  constructor(options: TestSequencerOptions) {
    super(options);
    this.passWithNoTests = options.globalConfig?.passWithNoTests ?? false;
    this.isWatchAll = options.globalConfig?.watchAll === true;
    this.isWatchMode =
      options.globalConfig?.watch === true || this.isWatchAll;
  }

  /**
   * Filters and sorts the test list to only include tests affected by
   * changed files (determined via git merge-base diff against the default branch).
   */
  override async sort(tests: Array<Test>): Promise<Array<Test>> {
    const firstTest = tests[0];
    
    if (!firstTest) {
      return [];
    }

    // `jest --all` or watchAll (user pressed "a" in watch mode) means "run everything".
    if (process.argv.includes("--all") || this.isWatchAll) {
      return tests;
    }

    try {
      const rootDir = firstTest.context.config.rootDir;
      const gitRoot = getGitRoot(rootDir);
      const changedFiles = getChangedFiles(gitRoot);

      // The sequencer receives the full test list from Jest — use it as the tests list.
      const testPaths = tests.map((t) => t.path);

      const { affectedTestFiles } = getAffectedTests({
        root: gitRoot,
        changedFiles,
        tests: testPaths,
      });

      const affectedSet = new Set(affectedTestFiles);
      const filtered = tests.filter((t) => affectedSet.has(t.path));

      if (
        tests.length > 0 &&
        filtered.length === 0 &&
        !this.passWithNoTests &&
        !this.isWatchMode
      ) {
        // Early exit if we filtered to 0 tests, passWithNoTests is not enabled,
        // and we're not in watch mode (where Jest must stay alive for re-runs).
        process.exit(0);
      }

      return filtered;
    } catch {
      // Fallback: run all tests in original order when git/graph fails
      return tests;
    }
  }
}

export default SollSequencer;
