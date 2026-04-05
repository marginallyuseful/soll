/**
 * Jest watch plugin that filters test suites to affected files.
 *
 * When active in watch mode, this plugin hooks into `shouldRunTestSuite`
 * to skip test files that aren't affected by the current git changes.
 * The affected set is cached per watch run to avoid recomputing the
 * import graph for every suite.
 *
 * File discovery is handled automatically by the native addon via git,
 * so no explicit include list is needed.
 */

import type { JestHookSubscriber, UsageData } from "jest-watcher";
import { getChangedFiles, getGitRoot } from "./git";
import * as path from "path";

/** Options passed to watch plugins by Jest. */
interface WatchPluginOptions {
  config: { rootDir: string };
  stdin: NodeJS.ReadStream;
  stdout: NodeJS.WriteStream;
}

/** Jest watch plugin that scopes test runs to files affected by git changes. */
class FileScoprWatchPlugin {
  private readonly gitRoot: string;
  /** Lazily computed set of absolute paths of affected files, cached per watch run. */
  private affectedSet: Set<string> | null = null;

  /** Whether git initialization failed — disables filtering for this session. */
  private readonly disabled: boolean;

  constructor(options: WatchPluginOptions) {
    try {
      this.gitRoot = getGitRoot(options.config.rootDir);
      this.disabled = false;
    } catch {
      this.gitRoot = options.config.rootDir;
      this.disabled = true;
    }
  }

  /**
   * Registers the `shouldRunTestSuite` hook with Jest's watch system.
   * Returns `true` only for test files in the affected set.
   */
  apply(hooks: JestHookSubscriber): void {
    hooks.shouldRunTestSuite((testSuiteInfo) => {
      // `jest --watchAll` means "run everything" — skip filtering.
      if (process.argv.includes("--watchAll") || this.disabled) {
        return Promise.resolve(true);
      }
      const affected = this.getAffectedSet();
      // Empty set from a failed getAffectedSet() means run everything
      if (affected.size === 0) {
        return Promise.resolve(true);
      }
      return Promise.resolve(affected.has(testSuiteInfo.testPath));
    });

    hooks.onFileChange(() => {
      // Invalidate cache when files change so the next run recomputes
      this.affectedSet = null;
    });
  }

  /** Returns usage info displayed in the Jest watch menu. */
  getUsageInfo(): UsageData {
    return {
      key: "s",
      prompt: "filter by file-scopr affected files",
    };
  }

  /**
   * Computes or returns the cached affected file set.
   * Uses the native addon directly to get all affected files (not just tests).
   * Jest calls shouldRunTestSuite for each test file, so we just check membership.
   */
  private getAffectedSet(): Set<string> {
    if (this.affectedSet === null) {
      try {
        // eslint-disable-next-line @typescript-eslint/no-require-imports
        const { FileScope } = require("@file-scopr/native");
        const changedFiles = getChangedFiles(this.gitRoot);
        const scope = new FileScope({ root: this.gitRoot, include: [] });
        const result = scope.getAffectedFiles(changedFiles);
        const affectedPaths = new Set(
          result.affectedFiles.map((f: { path: string }) =>
            path.resolve(this.gitRoot, f.path)
          )
        );
        this.affectedSet = affectedPaths;
      } catch {
        // Fallback: empty set signals apply() to run all tests
        return new Set();
      }
    }
    return this.affectedSet;
  }
}

export default FileScoprWatchPlugin;
