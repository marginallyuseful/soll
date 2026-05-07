import sollPlugin from "@marginallyuseful/soll-eslint-plugin";
import tsParser from "@typescript-eslint/parser";
import tsPlugin from "@typescript-eslint/eslint-plugin";

export default [
  {
    ignores: [
      "**/dist/**",
      "**/node_modules/**",
      "**/.next/**",
      "**/target/**",
      "**/.git/**",
      "packages/eslint-plugin/__fixtures__/**",
      // The eslint-plugin ships as a standalone npm package; its own source
      // must keep `@marginallyuseful/soll-native` (the published name) and
      // local `./*.ts` imports rather than the workspace-only `-/` alias.
      "packages/eslint-plugin/src/**",
      "spikes/**",
      "sites/landing/**",
      "**/build/**",
      // GitHub Actions live in their own sub-workspace (`.github/actions/`)
      // with a tsconfig that does not declare the `-/*` alias, so rewriting
      // sibling imports to that form would break their tests at runtime.
      ".github/actions/**",
      // Pi extension code is loaded by the pi runtime, which has its own
      // path-alias resolution. Don't rewrite imports here — the runtime
      // implications aren't covered by this repo's test suite.
      ".pi/**",
    ],
  },
  {
    // Register `@typescript-eslint` so that pre-existing
    // `eslint-disable-next-line @typescript-eslint/...` directives in
    // source files (e.g. `crates/napi/src/index.ts`) resolve to a known
    // rule definition. We don't enable any of these rules — they stay
    // off for now — but ESLint v9 errors out if a directive names an
    // unknown rule.
    plugins: { "@typescript-eslint": tsPlugin },
    linterOptions: {
      reportUnusedDisableDirectives: "off",
    },
  },
  {
    files: ["**/*.{ts,tsx,mts,cts}"],
    languageOptions: {
      parser: tsParser,
      ecmaVersion: "latest",
      sourceType: "module",
    },
    plugins: { soll: sollPlugin },
    rules: { "soll/prefer-root-relative-imports": "error" },
  },
  {
    files: ["**/*.{js,mjs,cjs,jsx}"],
    languageOptions: {
      ecmaVersion: "latest",
      sourceType: "module",
    },
    plugins: { soll: sollPlugin },
    rules: { "soll/prefer-root-relative-imports": "error" },
  },
];
