/**
 * @marginallyuseful/soll-eslint-plugin
 *
 * ESLint plugin enforcing workspace-root-relative imports.
 */

import type { ESLint } from "eslint";

const meta = {
  name: "@marginallyuseful/soll-eslint-plugin",
  version: "0.1.0",
} as const;

const plugin: ESLint.Plugin = {
  meta,
  rules: {},
  configs: {},
};

export default plugin;
