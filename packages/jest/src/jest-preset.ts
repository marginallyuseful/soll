/**
 * Jest preset configuration for @soll/jest.
 *
 * When a user sets `"preset": "@soll/jest"` in their Jest config,
 * this preset automatically configures the test sequencer and watch plugin
 * so that only tests affected by git changes are run.
 */

import { createRequire } from "node:module";

const require = createRequire(import.meta.url);

const preset: { testSequencer: string; watchPlugins: string[] } = {
  testSequencer: require.resolve("./sequencer.js"),
  watchPlugins: [require.resolve("./watch-plugin.js")],
};

export default preset;
