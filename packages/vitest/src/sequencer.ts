/**
 * Custom Vitest sequencer that filters test suites to only affected files.
 *
 * When configured as `sequence.sequencer` in Vitest config, this sequencer
 * uses the soll import graph to determine which tests are affected by the
 * current set of changed files and skips the rest.
 *
 * File discovery is handled automatically by the native addon via git,
 * so no explicit include list is needed.
 */

import { BaseSequencer } from "vitest/node";
import type { TestSpecification } from "vitest/node";
import { getGitRoot, getChangedFiles } from "-/crates/napi/src/index.ts";
import { getAffectedTests } from "-/packages/vitest/src/index.ts";

/** Vitest sequencer that scopes test runs to files affected by git changes. */
export default class SollSequencer extends BaseSequencer {
  constructor(ctx: ConstructorParameters<typeof BaseSequencer>[0]) {
    super(ctx);
    if (ctx.config.watch) {
      patchPrintNoTestFound(ctx);
    }
  }

  /**
   * Filters and sorts the test list to only include tests affected by
   * changed files (determined via git merge-base diff against the default branch).
   */
  override async sort(files: TestSpecification[]): Promise<TestSpecification[]> {
    const firstFile = files[0];

    if (!firstFile) {
      return [];
    }

    // `vitest --changed false` or explicit run-all flags mean "run everything".
    if (this.ctx.config.changed === false) {
      return files;
    }

    try {
      const root = this.ctx.config.root;
      const gitRoot = getGitRoot(root);
      const changedFiles = getChangedFiles(gitRoot);

      // The sequencer receives the full test list — use it as the tests list.
      const testPaths = files.map((f) => f.moduleId);

      const { affectedTestFiles } = getAffectedTests({
        root: gitRoot,
        changedFiles,
        tests: testPaths,
      });

      const affectedSet = new Set(affectedTestFiles);
      const filtered = files.filter((f) => affectedSet.has(f.moduleId));

      if (files.length > 0 && filtered.length === 0 && !this.ctx.config.watch) {
        // Early exit when we filtered to 0 tests and not in watch mode.
        process.exit(0);
      }

      return filtered;
    } catch {
      // Fallback: run all tests in original order when git/graph fails
      return files;
    }
  }
}

/**
 * Replaces `ctx.logger.printNoTestFound` with a message that explains
 * the empty result is intentional (no affected tests), not a misconfiguration.
 *
 * Vitest calls `printNoTestFound` from `BaseReporter.onTestRunEnd` when
 * the sequencer returns an empty list. The default message — "No test files
 * found" — is misleading when the sequencer intentionally filtered everything.
 *
 * This is a monkey-patch of a Vitest internal. The API canary tests in
 * `sequencer.test.ts` will break if Vitest renames or removes the method.
 */
function patchPrintNoTestFound(
  ctx: ConstructorParameters<typeof BaseSequencer>[0],
): void {
  const logger = ctx.logger as { printNoTestFound?: unknown; log?: (msg: string) => void };
  logger.printNoTestFound = () => {
    logger.log?.("No affected tests for current changes — watching for file changes\n");
  };
}
