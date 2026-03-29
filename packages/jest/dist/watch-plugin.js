"use strict";
/**
 * Jest watch plugin that filters test suites to affected files.
 *
 * When active in watch mode, this plugin hooks into `shouldRunTestSuite`
 * to skip test files that aren't affected by the current git changes.
 * The affected set is cached per watch run to avoid recomputing the
 * import graph for every suite.
 */
Object.defineProperty(exports, "__esModule", { value: true });
const discovery_1 = require("./discovery");
const git_1 = require("./git");
const index_1 = require("./index");
/** Jest watch plugin that scopes test runs to files affected by git changes. */
class FileScoprWatchPlugin {
    constructor(options) {
        /** Lazily computed affected file set, cached for the current watch run. */
        this.affectedSet = null;
        this.rootDir = options.config.rootDir;
    }
    /**
     * Registers the `shouldRunTestSuite` hook with Jest's watch system.
     * Returns `true` only for test files in the affected set.
     */
    apply(hooks) {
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
    getUsageInfo() {
        return {
            key: "s",
            prompt: "filter by file-scopr affected files",
        };
    }
    /** Computes or returns the cached affected test file set. */
    getAffectedSet() {
        if (this.affectedSet === null) {
            const include = (0, discovery_1.discoverSourceFiles)(this.rootDir);
            const changedFiles = (0, git_1.getChangedFiles)(this.rootDir);
            const { affectedTestFiles } = (0, index_1.getAffectedTests)({
                root: this.rootDir,
                include,
                changedFiles,
            });
            this.affectedSet = new Set(affectedTestFiles);
        }
        return this.affectedSet;
    }
}
exports.default = FileScoprWatchPlugin;
//# sourceMappingURL=watch-plugin.js.map