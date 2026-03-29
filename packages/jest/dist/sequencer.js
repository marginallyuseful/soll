"use strict";
/**
 * Custom Jest TestSequencer that filters test suites to only affected files.
 *
 * When configured as `testSequencer` in Jest config (or via the preset),
 * this sequencer uses the file-scopr import graph to determine which tests
 * are affected by the current set of changed files and skips the rest.
 */
var __importDefault = (this && this.__importDefault) || function (mod) {
    return (mod && mod.__esModule) ? mod : { "default": mod };
};
Object.defineProperty(exports, "__esModule", { value: true });
const test_sequencer_1 = __importDefault(require("@jest/test-sequencer"));
const discovery_1 = require("./discovery");
const git_1 = require("./git");
const index_1 = require("./index");
/** Jest TestSequencer that scopes test runs to files affected by git changes. */
class FileScoprSequencer extends test_sequencer_1.default {
    /**
     * Filters and sorts the test list to only include tests affected by
     * changed files (determined via git merge-base diff against the default branch).
     */
    async sort(tests) {
        if (tests.length === 0) {
            return [];
        }
        // `jest --all` means "run everything" — skip filtering.
        if (process.argv.includes("--all")) {
            return tests;
        }
        const rootDir = tests[0].context.config.rootDir;
        const include = (0, discovery_1.discoverSourceFiles)(rootDir);
        const changedFiles = (0, git_1.getChangedFiles)(rootDir);
        const { affectedTestFiles } = (0, index_1.getAffectedTests)({
            root: rootDir,
            include,
            changedFiles,
        });
        const affectedSet = new Set(affectedTestFiles);
        return tests.filter((t) => affectedSet.has(t.path));
    }
}
exports.default = FileScoprSequencer;
//# sourceMappingURL=sequencer.js.map