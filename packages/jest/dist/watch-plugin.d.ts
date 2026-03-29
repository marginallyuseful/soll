/**
 * Jest watch plugin that filters test suites to affected files.
 *
 * When active in watch mode, this plugin hooks into `shouldRunTestSuite`
 * to skip test files that aren't affected by the current git changes.
 * The affected set is cached per watch run to avoid recomputing the
 * import graph for every suite.
 */
import type { JestHookSubscriber, UsageData } from "jest-watcher";
/** Options passed to watch plugins by Jest. */
interface WatchPluginOptions {
    config: {
        rootDir: string;
    };
    stdin: NodeJS.ReadStream;
    stdout: NodeJS.WriteStream;
}
/** Jest watch plugin that scopes test runs to files affected by git changes. */
declare class FileScoprWatchPlugin {
    private readonly rootDir;
    /** Lazily computed affected file set, cached for the current watch run. */
    private affectedSet;
    constructor(options: WatchPluginOptions);
    /**
     * Registers the `shouldRunTestSuite` hook with Jest's watch system.
     * Returns `true` only for test files in the affected set.
     */
    apply(hooks: JestHookSubscriber): void;
    /** Returns usage info displayed in the Jest watch menu. */
    getUsageInfo(): UsageData;
    /** Computes or returns the cached affected test file set. */
    private getAffectedSet;
}
export default FileScoprWatchPlugin;
//# sourceMappingURL=watch-plugin.d.ts.map