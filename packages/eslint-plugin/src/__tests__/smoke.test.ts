import { describe, test, expect } from "bun:test";
import { ESLint } from "eslint";
import tsParser from "@typescript-eslint/parser";
import { resolve } from "node:path";
import { readFileSync } from "node:fs";
import "./_fixtures.ts";
import plugin from "../index.ts";
import { _resetState } from "../graph.ts";

const FIXTURES = resolve(import.meta.dirname, "../../__fixtures__");

describe("plugin smoke (programmatic ESLint)", () => {
  test("loads the plugin and reports a fixable violation on a basic-fixture file", async () => {
    _resetState();

    const eslint = new ESLint({
      cwd: resolve(FIXTURES, "basic"),
      overrideConfigFile: true,
      overrideConfig: [
        {
          files: ["**/*.ts"],
          languageOptions: {
            parser: tsParser,
            ecmaVersion: "latest",
            sourceType: "module",
          },
          plugins: { soll: plugin as never },
          rules: { "soll/prefer-root-relative-imports": "error" },
        },
      ],
      fix: false,
    });

    const file = resolve(FIXTURES, "basic/src/index.ts");
    const results = await eslint.lintText(readFileSync(file, "utf8"), { filePath: file });

    expect(results).toHaveLength(1);
    const messages = results[0]!.messages;
    // Two `./*.ts` imports in basic/src/index.ts → two reports.
    expect(messages).toHaveLength(2);
    expect(messages.every((m) => m.ruleId === "soll/prefer-root-relative-imports")).toBe(true);
    expect(messages.every((m) => m.fix !== undefined)).toBe(true);
  });
});
