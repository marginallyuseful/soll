"use strict";
/**
 * Jest preset configuration for @file-scopr/jest.
 *
 * When a user sets `"preset": "@file-scopr/jest"` in their Jest config,
 * this preset automatically configures the test sequencer and watch plugin
 * so that only tests affected by git changes are run.
 */
module.exports = {
    testSequencer: require.resolve("./sequencer"),
    watchPlugins: [require.resolve("./watch-plugin")],
};
//# sourceMappingURL=jest-preset.js.map