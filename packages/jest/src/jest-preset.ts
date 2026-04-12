/**
 * Jest preset configuration for @soll/jest.
 *
 * When a user sets `"preset": "@soll/jest"` in their Jest config,
 * this preset automatically configures the test sequencer and watch plugin
 * so that only tests affected by git changes are run.
 */

module.exports = {
  testSequencer: require.resolve("./sequencer"),
  watchPlugins: [require.resolve("./watch-plugin")],
};
