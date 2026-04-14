/**
 * Jest watch plugin for soll.
 *
 * Test filtering is handled entirely by the sequencer (SollSequencer).
 * The watch plugin cannot reliably detect watchAll mode — pressing "a"
 * in watch mode updates globalConfig but not process.argv — so it does
 * not double-filter via shouldRunTestSuite.
 */

import type { JestHookSubscriber, UsageData } from "jest-watcher";

/** Options passed to watch plugins by Jest. */
interface WatchPluginOptions {
  config: Record<string, unknown>;
  stdin: NodeJS.ReadStream;
  stdout: NodeJS.WriteStream;
}

/** Jest watch plugin that registers soll in the Jest watch menu. */
class SollWatchPlugin {
  constructor(_options: WatchPluginOptions) {}

  /**
   * Registers hooks with Jest's watch system.
   * shouldRunTestSuite always returns true — the sequencer handles filtering.
   */
  apply(hooks: JestHookSubscriber): void {
    hooks.shouldRunTestSuite(async () => true);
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
