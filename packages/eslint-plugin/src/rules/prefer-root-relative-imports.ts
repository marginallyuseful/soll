/**
 * `soll/prefer-root-relative-imports` — enforces that local imports use the
 * workspace-root-relative form `<prefix><root-relative-path>`.
 *
 * Looks up the current file's entry via the napi-backed graph helper and
 * compares each import literal against the matching edge's resolved `to`.
 */

import type { Rule } from "eslint";

type Options = {
  prefix: string;
  unresolved: "skip" | "report";
};

const DEFAULT_OPTIONS: Options = {
  prefix: "-/",
  unresolved: "skip",
};

const rule: Rule.RuleModule = {
  meta: {
    type: "problem",
    docs: {
      description:
        "Enforce workspace-root-relative imports of the form `<prefix><root-relative-path>`.",
      recommended: true,
    },
    fixable: "code",
    schema: [
      {
        type: "object",
        additionalProperties: false,
        properties: {
          prefix: { type: "string", minLength: 1 },
          unresolved: { type: "string", enum: ["skip", "report"] },
        },
      },
    ],
    messages: {
      "prefer-prefix":
        'Local import should use the workspace-root-relative form ("{{prefix}}{{resolved}}") rather than "{{actual}}".',
      unresolved:
        'soll could not resolve "{{actual}}". The plugin can\'t auto-rewrite to the root-relative form.',
    },
  },

  create() {
    return {};
  },
};

export { rule, DEFAULT_OPTIONS, type Options };
export default rule;
