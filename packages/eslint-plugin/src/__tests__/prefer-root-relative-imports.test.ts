import { describe, it } from "bun:test";
import { RuleTester } from "eslint";
import { resolve } from "node:path";
import "./_fixtures.ts";
import rule from "../rules/prefer-root-relative-imports.ts";
import { _resetState } from "../graph.ts";

// RuleTester needs `describe`/`it` injected from the test runner.
RuleTester.describe = describe;
RuleTester.it = it;

const FIXTURES = resolve(import.meta.dirname, "../../__fixtures__");

const tester = new RuleTester({
  languageOptions: {
    ecmaVersion: "latest",
    sourceType: "module",
  },
});

describe("prefer-root-relative-imports — scaffold", () => {
  // Every test resets state because RuleTester does not call beforeEach.
  _resetState();

  tester.run("prefer-root-relative-imports", rule, {
    valid: [
      {
        // Trivial baseline: the rule is wired up and has no findings yet.
        code: "export const x = 1;",
        filename: resolve(FIXTURES, "basic/src/index.ts"),
      },
    ],
    invalid: [
      {
        // Sibling import that should be rewritten to workspace-root-relative.
        code: 'import { helper } from "./helper.ts";\nimport { util } from "./util.ts";\nexport const v = helper(util);\n',
        filename: resolve(FIXTURES, "basic/src/index.ts"),
        output:
          'import { helper } from "-/src/helper.ts";\nimport { util } from "-/src/util.ts";\nexport const v = helper(util);\n',
        errors: [
          {
            messageId: "prefer-prefix",
            data: { prefix: "-/", resolved: "src/helper.ts", actual: "./helper.ts" },
          },
          {
            messageId: "prefer-prefix",
            data: { prefix: "-/", resolved: "src/util.ts", actual: "./util.ts" },
          },
        ],
      },
    ],
  });
});
