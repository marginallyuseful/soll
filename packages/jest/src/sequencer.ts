/**
 * Custom Jest TestSequencer that filters test suites to only affected files.
 *
 * When configured as `testSequencer` in Jest config (or via the preset),
 * this sequencer uses the file-scopr import graph to determine which tests
 * are affected by the current set of changed files and skips the rest.
 *
 * File discovery is handled automatically by the native addon via git,
 * so no explicit include list is needed.
 */

import type { Test } from "@jest/test-result";
import Sequencer from "@jest/test-sequencer";
import { getChangedFiles, getGitRoot } from "./git";
import { getAffectedTests } from "./index";

/** Jest TestSequencer that scopes test runs to files affected by git changes. */
class FileScoprSequencer extends Sequencer {
  /**
   * Filters and sorts the test list to only include tests affected by
   * changed files (determined via git merge-base diff against the default branch).
   */
  override async sort(tests: Array<Test>): Promise<Array<Test>> {
    if (tests.length === 0) {
      return [];
    }

    // `jest --all` means "run everything" — skip filtering.
    if (process.argv.includes("--all")) {
      return tests;
    }

    try {
      const firstTest = tests[0];
      if (!firstTest) return tests;
      const rootDir = firstTest.context.config.rootDir;
      const gitRoot = getGitRoot(rootDir);
      const changedFiles = getChangedFiles(rootDir);

      const { affectedTestFiles } = getAffectedTests({
        root: gitRoot,
        changedFiles,
      });

      const affectedSet = new Set(affectedTestFiles);
      return tests.filter((t) => affectedSet.has(t.path));
    } catch {
      // Fallback: run all tests in original order when git/graph fails
      return tests;
    }
  }
}

export default FileScoprSequencer;
