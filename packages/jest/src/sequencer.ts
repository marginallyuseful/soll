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
import { getGitRoot, getChangedFiles } from "@file-scopr/native";
import { getAffectedTests } from "-/packages/jest/src/index.ts";

/**
 * Constructor options provided by Jest 30+.
 * Jest 29 passes no arguments; Jest 30+ passes `{ contexts, globalConfig }`.
 */
interface SequencerOptions {
  globalConfig?: {
    passWithNoTests?: boolean;
  };
  [key: string]: unknown;
}

/** Jest TestSequencer that scopes test runs to files affected by git changes. */
class FileScoprSequencer extends Sequencer {
  /** Global config from Jest 30+, undefined on Jest 29. */
  private readonly globalConfig: SequencerOptions["globalConfig"];

  constructor(options?: SequencerOptions) {
    super();
    // Jest 29 passes no arguments; Jest 30+ passes `{ contexts, globalConfig }`.
    this.globalConfig = options?.globalConfig;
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

    // `jest --all` means "run everything" — skip filtering.
    if (process.argv.includes("--all")) {
      return tests;
    }

    try {
      const rootDir = firstTest.context.config.rootDir;
      const gitRoot = getGitRoot(rootDir);
      const changedFiles = getChangedFiles(rootDir);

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
        this.globalConfig?.passWithNoTests !== true
      ) {
        // early exit if we filtered to 0 tests and passWithNoTests is not enabled
        process.exit(0);
      }

      return filtered;
    } catch {
      // Fallback: run all tests in original order when git/graph fails
      return tests;
    }
  }
}

export default FileScoprSequencer;
