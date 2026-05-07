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
    invalid: [],
  });
});
