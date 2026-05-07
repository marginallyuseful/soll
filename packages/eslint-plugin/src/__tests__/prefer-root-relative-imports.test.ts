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
      {
        // Already-correct: literal already equals "-/<edge.to>" — no report, no fix.
        code: 'import { b } from "-/src/b.ts";\nexport const a = b + 1;\n',
        filename: resolve(FIXTURES, "already-correct/src/a.ts"),
      },
      {
        // External package — soll places it in `externalImports[]`, not `imports[]`.
        // The literal has no matching file→file edge; the rule silently passes.
        code: 'import pkg from "some-pkg";\nexport const x = pkg;\n',
        filename: resolve(FIXTURES, "external/src/main.ts"),
      },
      {
        // Default `unresolved: "skip"` — soll cannot resolve, rule passes silently.
        code: 'import { thing } from "./does-not-exist.ts";\nexport const x = thing;\n',
        filename: resolve(FIXTURES, "unresolved/src/main.ts"),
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
      {
        // Single-quote source — autofix preserves the quote style.
        code: "import { helper } from './helper.ts';\nexport const v = helper;\n",
        filename: resolve(FIXTURES, "basic/src/index.ts"),
        output: "import { helper } from '-/src/helper.ts';\nexport const v = helper;\n",
        errors: [
          {
            messageId: "prefer-prefix",
            data: { prefix: "-/", resolved: "src/helper.ts", actual: "./helper.ts" },
          },
        ],
      },
      {
        // Opt-in `unresolved: "report"` — rule reports, no autofix.
        code: 'import { thing } from "./does-not-exist.ts";\nexport const x = thing;\n',
        filename: resolve(FIXTURES, "unresolved/src/main.ts"),
        options: [{ unresolved: "report" }],
        // No `output` — RuleTester treats absence as "no fix expected".
        errors: [
          {
            messageId: "unresolved",
            data: { actual: "./does-not-exist.ts" },
          },
        ],
      },
      {
        // `export … from` re-export.
        code: 'export { helper } from "./helper.ts";\n',
        filename: resolve(FIXTURES, "basic/src/index.ts"),
        output: 'export { helper } from "-/src/helper.ts";\n',
        errors: [
          {
            messageId: "prefer-prefix",
            data: { prefix: "-/", resolved: "src/helper.ts", actual: "./helper.ts" },
          },
        ],
      },
      {
        // `export *` re-export.
        code: 'export * from "./util.ts";\n',
        filename: resolve(FIXTURES, "basic/src/index.ts"),
        output: 'export * from "-/src/util.ts";\n',
        errors: [
          {
            messageId: "prefer-prefix",
            data: { prefix: "-/", resolved: "src/util.ts", actual: "./util.ts" },
          },
        ],
      },
      {
        // Custom prefix: same shape as the basic happy path but the rule option
        // overrides the default "-/" with "~/".
        code: 'import { helper } from "./helper.ts";\nexport const v = helper;\n',
        filename: resolve(FIXTURES, "basic/src/index.ts"),
        options: [{ prefix: "~/" }],
        output: 'import { helper } from "~/src/helper.ts";\nexport const v = helper;\n',
        errors: [
          {
            messageId: "prefer-prefix",
            data: { prefix: "~/", resolved: "src/helper.ts", actual: "./helper.ts" },
          },
        ],
      },
      {
        // Workspace package referenced by its npm name. Soll's resolver follows
        // the package.json `main` field into the sibling source. The rule
        // rewrites to the prefix form.
        code: 'import { sibling } from "@scope/sibling";\nexport const main = sibling;\n',
        filename: resolve(FIXTURES, "workspace-package-name/packages/main/src/index.ts"),
        output:
          'import { sibling } from "-/packages/sibling/src/index.ts";\nexport const main = sibling;\n',
        errors: [
          {
            messageId: "prefer-prefix",
            data: {
              prefix: "-/",
              resolved: "packages/sibling/src/index.ts",
              actual: "@scope/sibling",
            },
          },
        ],
      },
    ],
  });
});
