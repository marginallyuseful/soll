/**
 * Custom Jest TestSequencer that filters test suites to only affected files.
 *
 * When configured as `testSequencer` in Jest config (or via the preset),
 * this sequencer uses the file-scopr import graph to determine which tests
 * are affected by the current set of changed files and skips the rest.
 */
import type { Test } from "@jest/test-result";
import Sequencer from "@jest/test-sequencer";
/** Jest TestSequencer that scopes test runs to files affected by git changes. */
declare class FileScoprSequencer extends Sequencer {
    /**
     * Filters and sorts the test list to only include tests affected by
     * changed files (determined via git merge-base diff against the default branch).
     */
    sort(tests: Array<Test>): Promise<Array<Test>>;
}
export default FileScoprSequencer;
//# sourceMappingURL=sequencer.d.ts.map