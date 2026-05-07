/**
 * @marginallyuseful/soll-eslint-plugin
 *
 * ESLint plugin enforcing workspace-root-relative imports.
 */

import type { ESLint, Linter } from "eslint";
import preferRootRelativeImports from "./rules/prefer-root-relative-imports.ts";

const meta = {
  name: "@marginallyuseful/soll-eslint-plugin",
  version: "0.1.0",
} as const;

const recommended: Linter.Config[] = [
  {
    rules: {
      "soll/prefer-root-relative-imports": "error",
    },
  },
];

const plugin: ESLint.Plugin = {
  meta,
  rules: {
    "prefer-root-relative-imports": preferRootRelativeImports,
  },
  configs: {
    recommended,
  },
};

export { preferRootRelativeImports, recommended };
export default plugin;
