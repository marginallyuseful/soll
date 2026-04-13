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
import { Soll, getGitRoot, getChangedFiles, type SollInstance } from "-/crates/napi/src/index.ts";
import * as path from "path";

/** Options passed to watch plugins by Jest. */
interface WatchPluginOptions {
  config: Record<string, unknown>;
  stdin: NodeJS.ReadStream;
  stdout: NodeJS.WriteStream;
}

/** Jest watch plugin that scopes test runs to files affected by git changes. */
class SollWatchPlugin {
  private readonly gitRoot: string | null;

  /** Absolute paths of tests to run, computed eagerly on each file change. Null means run all. */
  private testsToRun: Set<string> | null = null;

  private readonly scope: SollInstance | null;

  constructor(_options: WatchPluginOptions) {
    try {
      this.gitRoot = getGitRoot();
      this.scope = new Soll({ root: this.gitRoot, include: [] });
    } catch {
      this.gitRoot = null;
      this.scope = null;
    }
  }

  /**
   * Registers hooks with Jest's watch system.
   * onFileChange computes the affected set eagerly.
   * shouldRunTestSuite checks membership against the precomputed set.
   */
  apply(hooks: JestHookSubscriber): void {
    hooks.onFileChange(() => {
      try {
        if (!this.gitRoot || !this.scope) return;
        const changedFiles = getChangedFiles(this.gitRoot);
        this.scope.rebuild(changedFiles);
        const result = this.scope.getAffectedFiles(changedFiles);
        this.testsToRun = new Set(
          result.affectedFiles.map((f: { path: string }) =>
            path.resolve(this.gitRoot!, f.path)
          )
        );
      } catch {
        this.testsToRun = null;
      }
    });

    hooks.shouldRunTestSuite(async (testSuiteInfo) => {
      if (process.argv.includes("--watchAll") || !this.scope || this.testsToRun === null) {
        return true;
      }

      return this.testsToRun.has(testSuiteInfo.testPath);
    });
  }

  /** Returns usage info displayed in the Jest watch menu. */
  getUsageInfo(): UsageData {
    return {
      key: "s",
      prompt: "filter by soll affected files",
    };
  }
}

export default SollWatchPlugin;
