/**
 * Jest watch plugin that filters test suites to affected files.
 *
 * When active in watch mode, this plugin hooks into `shouldRunTestSuite`
 * to skip test files that aren't affected by the current git changes.
 * The affected set is cached per watch run to avoid recomputing the
 * import graph for every suite.
 */

import type { JestHookSubscriber, UpdateConfigCallback, UsageData } from "jest-watcher";
import { discoverSourceFiles } from "./discovery";
import { getChangedFiles } from "./git";
import { getAffectedTests } from "./index";

/** Options passed to watch plugins by Jest. */
interface WatchPluginOptions {
  config: { rootDir: string };
  stdin: NodeJS.ReadStream;
  stdout: NodeJS.WriteStream;
}

/** Jest watch plugin that scopes test runs to files affected by git changes. */
class FileScoprWatchPlugin {
  private readonly rootDir: string;
  /** Lazily computed affected file set, cached for the current watch run. */
  private affectedSet: Set<string> | null = null;

  constructor(options: WatchPluginOptions) {
    this.rootDir = options.config.rootDir;
  }

  /**
   * Registers the `shouldRunTestSuite` hook with Jest's watch system.
   * Returns `true` only for test files in the affected set.
   */
  apply(hooks: JestHookSubscriber): void {
    hooks.shouldRunTestSuite((testSuiteInfo) => {
      // `jest --watchAll` means "run everything" — skip filtering.
      if (process.argv.includes("--watchAll")) {
        return Promise.resolve(true);
      }
      const affected = this.getAffectedSet();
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

  /** Computes or returns the cached affected test file set. */
  private getAffectedSet(): Set<string> {
    if (this.affectedSet === null) {
      const include = discoverSourceFiles(this.rootDir);
      const changedFiles = getChangedFiles(this.rootDir);
      const { affectedTestFiles } = getAffectedTests({
        root: this.rootDir,
        include,
        changedFiles,
      });
      this.affectedSet = new Set(affectedTestFiles);
    }
    return this.affectedSet;
  }
}

export default FileScoprWatchPlugin;
