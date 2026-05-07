/**
 * `soll/prefer-root-relative-imports` — enforces that local imports use the
 * workspace-root-relative form `<prefix><root-relative-path>`.
 *
 * Looks up the current file's entry via the napi-backed graph helper and
 * compares each import literal against the matching edge's resolved `to`.
 */

import type { Rule } from "eslint";
import type { Node, Literal } from "estree";
import { getEntryForFile } from "./graph.ts";

type Options = {
  prefix: string;
  unresolved: "skip" | "report";
};

const DEFAULT_OPTIONS: Options = {
  prefix: "-/",
  unresolved: "skip",
};

function readOptions(raw: unknown): Options {
  const parsed = (raw && typeof raw === "object" ? raw : {}) as Partial<Options>;
  return {
    prefix:
      typeof parsed.prefix === "string" && parsed.prefix.length > 0
        ? parsed.prefix
        : DEFAULT_OPTIONS.prefix,
    unresolved: parsed.unresolved === "report" ? "report" : DEFAULT_OPTIONS.unresolved,
  };
}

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

  create(context) {
    const options = readOptions(context.options[0]);
    const filename = context.filename;
    const entry = getEntryForFile(filename);
    if (!entry) return {};

    function check(literalNode: Literal & { value: string }): void {
      const literal = literalNode.value;
      const edge = entry!.imports.find((e) => e.rawSpecifier === literal);
      if (!edge) return; // external or unclassifiable; out of scope

      // Soll occasionally surfaces edges with `kind: "resolved"` but an
      // empty `to` (e.g. a workspace package whose `main` points at a
      // non-existent dist file). Treat those the same as `"unresolved"`
      // — we have no path to rewrite to.
      if (edge.kind === "unresolved" || edge.to === "") {
        if (options.unresolved === "report") {
          context.report({
            node: literalNode,
            messageId: "unresolved",
            data: { actual: literal },
          });
        }
        return;
      }

      const expected = options.prefix + edge.to;
      if (literal === expected) return;

      const quote = literalNode.raw && literalNode.raw[0] === "'" ? "'" : '"';
      context.report({
        node: literalNode,
        messageId: "prefer-prefix",
        data: { prefix: options.prefix, resolved: edge.to, actual: literal },
        fix(fixer) {
          return fixer.replaceText(literalNode, `${quote}${expected}${quote}`);
        },
      });
    }

    function literalArgument(arg: Node | null | undefined): (Literal & { value: string }) | null {
      if (arg && arg.type === "Literal" && typeof (arg as Literal).value === "string") {
        return arg as Literal & { value: string };
      }
      return null;
    }

    return {
      ImportDeclaration(node) {
        const src = node.source as Literal | null;
        if (src && typeof src.value === "string") check(src as Literal & { value: string });
      },
      ExportNamedDeclaration(node) {
        const src = node.source as Literal | null;
        if (src && typeof src.value === "string") check(src as Literal & { value: string });
      },
      ExportAllDeclaration(node) {
        const src = node.source as Literal | null;
        if (src && typeof src.value === "string") check(src as Literal & { value: string });
      },
      ImportExpression(node) {
        const lit = literalArgument(node.source as Node);
        if (lit) check(lit);
      },
      'CallExpression[callee.type="Identifier"][callee.name="require"]'(node: {
        arguments: Node[];
      }) {
        const lit = literalArgument(node.arguments[0]);
        if (lit) check(lit);
      },
    };
  },
};

export { rule, DEFAULT_OPTIONS, type Options };
export default rule;
