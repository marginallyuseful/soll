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
import { FileScope } from "@file-scopr/native";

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

  private readonly scope: FileScope;

  constructor(options: WatchPluginOptions) {
    try {
      this.gitRoot = getGitRoot(options.config.rootDir);
      this.disabled = false;
    } catch {
      this.gitRoot = options.config.rootDir;
      this.disabled = true;
    }

    this.scope = new FileScope({ root: this.gitRoot, include: [] });
  }

  /**
   * Registers the `shouldRunTestSuite` hook with Jest's watch system.
   * Returns `true` only for test files in the affected set.
   */
  apply(hooks: JestHookSubscriber): void {
    hooks.shouldRunTestSuite(async (testSuiteInfo) => {
      if (process.argv.includes("--watchAll") || this.disabled) {
        return true;
      }

      const affectedResult = this.getAffectedResult();

      if (affectedResult.runAll) {
        return true;
      }

      return affectedResult.affectedSet.has(testSuiteInfo.testPath);
    });

    hooks.onFileChange(() => {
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
  private getAffectedResult(): { runAll: true, affectedSet: null } | { runAll: false, affectedSet: Set<string> } {
    if (this.affectedSet === null) {
      try {
        const changedFiles = getChangedFiles(this.gitRoot);
        const result = this.scope.getAffectedFiles(changedFiles);
        const absolutePaths = result.affectedFiles.map((f: { path: string }) =>
          path.resolve(this.gitRoot, f.path)
        );
        this.affectedSet = new Set(absolutePaths);
      } catch {
        return {
          runAll: true,
          affectedSet: null
        }
      }
    }

    return {
      runAll: false,
      affectedSet: this.affectedSet
    };
  }
}

export default FileScoprWatchPlugin;
