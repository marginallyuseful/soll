# soll ESLint plugin (`@marginallyuseful/soll-eslint-plugin`) — Design

**Status:** Approved (brainstorming complete, awaiting plan)
**Date:** 2026-05-07
**Branch:** `feat/soll-plugin-eslint`
**Depends on:** napi `Soll.getGraph(extras?)` (already shipped on `feat/napi-get-graph`)

## Goal

A new ESLint plugin published as `@marginallyuseful/soll-eslint-plugin`. v1 contains a single autofixable rule, `prefer-root-relative-imports`, that enforces every local import (anything resolving to a file inside the workspace) be written in the workspace-root-relative form `<prefix><root-relative-path>` — `-/` by default, e.g. `import { Soll } from "-/crates/napi/src/index.ts"`.

The rule consults the napi `getGraph` to obtain the resolved root-relative path for every specifier in the file under lint. Mismatches between `<prefix><edge.to>` and the literal as written are reported and auto-rewritten.

## Why

The soll repo already uses this convention pervasively, encoded as `"paths": { "-/*": ["../../*"] }` in every package's `tsconfig.json`. A handful of files still slip through with sibling-relative (`./helper.ts`) or deep-relative (`../../../../crates/napi/src/path-utils.ts`) imports. We want a mechanical enforcement and dogfooded reference user.

The plugin is also intended as a public deliverable: downstream adopters of soll should be able to enforce the same convention with a configurable prefix.

## Non-goals

- v2 rules (anything beyond `prefer-root-relative-imports`).
- Legacy `.eslintrc` config support — flat-config-only, ESLint v9+.
- Performance benchmarking or graph-side caching of the napi result. Per the existing perf evidence, `getGraph` is sub-10ms; correctness wins. If a benchmark later proves cost is real, that's the trigger to add caching.
- Automatic discovery of the prefix from `tsconfig.json` — the prefix is supplied via the rule's options. Reading tsconfig is left to a future rule option if demand appears.
- Re-implementing module resolution. The plugin treats napi `getGraph` as the single source of truth for "what does this specifier resolve to."

---

## Audience

Both internal and external:
- The soll repo turns the rule on for itself and uses it as the dogfood reference.
- Downstream consumers install the plugin from npm and configure it in their flat config.

This drives prefix configurability and the "always-rewrite" treatment of workspace-package-name imports (see Rule semantics).

---

## Package layout & public surface

A new workspace package at `packages/eslint-plugin/`, mirroring the structure of `@marginallyuseful/soll-jest`, `…-vitest`, etc.

- Built with `@marginallyuseful/soll-build-tools` (`soll-build` cli) for dual ESM/CJS output.
- Extends `tsconfig.base.json`. Same `"paths": { "-/*": ["../../*"] }` mapping as siblings.
- `package.json` name: `@marginallyuseful/soll-eslint-plugin`.

**Exports:**

```ts
// Default export — flat-config-compatible plugin object.
export default {
  meta: { name: "@marginallyuseful/soll-eslint-plugin", version },
  rules: { "prefer-root-relative-imports": rule },
  configs: { recommended }, // populated below
};

// Named exports for à-la-carte usage.
export { rule as preferRootRelativeImports };
export const recommended: FlatConfig;
```

The `recommended` flat-config block enables the rule as `error` with default options:

```js
import sollPlugin from "@marginallyuseful/soll-eslint-plugin";

export default [
  {
    plugins: { soll: sollPlugin },
    rules: {
      "soll/prefer-root-relative-imports": "error",
    },
  },
];
```

Consumers pick the `"soll"` namespace; the plugin doesn't pin one.

**Peer dependencies:** `eslint >= 9`.

**Direct dependencies:** `@marginallyuseful/soll-native` (workspace dependency, pinned `workspace:*`). Not a peer because the plugin needs the exact napi shape it was built against.

---

## Rule: `prefer-root-relative-imports`

### Triggering AST sites

The rule fires on every string-literal specifier in the following positions, but only when the literal is statically determinable. Template literals, computed expressions, concatenations are skipped silently.

- `import x from "lit"`
- `import "lit"`
- `import type { … } from "lit"`
- `export { … } from "lit"`, `export * from "lit"`, `export * as ns from "lit"`
- `import("lit")` — argument must be a single string-literal `Literal` node.
- `require("lit")` — only when called as a free identifier `require`, argument must be a string literal.

### Decision per specifier

1. Look up the **current file's** entry in the graph (see Graph access below).
2. If no entry → silent skip.
3. Walk the entry's edges to find the one matching this AST literal:

| Match found in `imports[]` (file→file edge)? | `kind` | Action |
|---|---|---|
| yes | `resolved` / `typeOnly` / `dynamic` / `sideEffect` | If `literal === <prefix><edge.to>` → pass. Otherwise → report `prefer-prefix` + autofix to `<prefix><edge.to>`. |
| yes | `unresolved` | Per `unresolved` option: `"skip"` (default) → pass; `"report"` → report `unresolved`, no autofix. (`edge.to` may be empty or stale on unresolved edges; the rule never autofixes this case.) |
| no | n/a | Silent skip. The literal is either an external npm package (in which case it would appear in `entry.externalImports[]`, but we don't need to confirm) or a specifier soll couldn't classify; either way, not the rule's mandate. |

The rule consults only `entry.imports[]`. It does not use `entry.externalImports[]` — those entries carry `rawSpecifier: null` in v1, so per-literal matching against them isn't possible. "Not in `imports[]`" is sufficient evidence to leave the literal alone.

**Quote-style preservation.** The autofix preserves the original quote style (single vs double) of the literal. The fix touches only the specifier.

**No infinite-fix loop.** When the computed replacement equals the existing literal, no fix is emitted (defensive — should never fire given step 3 above, but guards against future changes).

### Workspace-package-name imports

When a literal like `@marginallyuseful/soll-native` resolves (per soll) to a file inside the workspace, the `imports[]` edge will carry it; the rule rewrites it to the prefix form (e.g. `-/crates/napi/src/index.ts`). This is non-configurable in v1 — consistency is the headline value, and that's what the soll repo wants.

### Diagnostics

Two `messageId`s on the rule:

- `prefer-prefix`: `Local import should use the workspace-root-relative form ("{{prefix}}{{resolved}}") rather than "{{actual}}".`
- `unresolved`: `soll could not resolve "{{actual}}". The plugin can't auto-rewrite to the root-relative form.` (Only emitted under `unresolved: "report"`.)

No internal logging or debug output.

### Rule options

```ts
type Options = {
  prefix?: string;                  // default: "-/"
  unresolved?: "skip" | "report";   // default: "skip"
};
```

Declared as a strict JSON Schema on the rule's `meta.schema` so ESLint validates user config at load time.

---

## Graph access

### Module-scoped state

```ts
type SollState = {
  root: string;            // absolute git root path
  instance: SollInstance;  // long-lived; reused across visits
};

let state: SollState | null = null;
```

The `Soll` *instance* is reused so napi-side state stays warm. The JS-side view of the graph (entries, edges) is **not** cached across calls.

### Per-file rule visit

1. `currentAbs = context.filename`.
2. Resolve the workspace root: `root = getGitRoot(dirname(currentAbs))`. If `state` is null or `state.root !== root`, evict and construct `state = { root, instance: new Soll({ root, include: [] }) }`. (Keying on root handles multi-root lint runs.)
3. Compute `currentRel` (root-relative).
4. `entries = state.instance.getGraph({ extras: [currentRel] })` — every visit, unconditionally. The `extras` ensures the file is in the graph even if brand new.
5. `entry = entries.find(e => e.path === currentRel)`.
6. If `entry === undefined` → silent skip (file is genuinely outside the workspace).
7. Walk the AST. For each candidate import literal, apply the decision in *Decision per specifier*.

### Why no JS-side cache

Per `getGraph` performance (sub-10ms), calling it once per linted file is well under ESLint's per-file overhead. Caching would introduce a stale-edges class of bug — if the user edits a file's imports between two lint passes, a cache would still report against the old edge set. The unconditional re-call eliminates that whole category. If a real benchmark later shows cost matters, that's the trigger to add caching, not now.

---

## Error handling

| Situation | Behaviour |
|---|---|
| `@marginallyuseful/soll-native` fails to load | Re-throw with prefix `[soll-eslint-plugin] failed to load @marginallyuseful/soll-native:`, then defer to soll-native's own descriptive error message. The plugin's README documents how soll-native distributes platform binaries; the runtime error doesn't paraphrase. |
| `getGitRoot` throws (file isn't under a git repo) | Silent skip the file. |
| `new Soll(...)` throws | Re-throw with `[soll-eslint-plugin]` context. The graph engine is broken; the run cannot produce reliable lint results. |
| `getGraph(...)` throws | Re-throw with `[soll-eslint-plugin]` context. |
| `entries.find(...)` returns `undefined` | Silent skip (Section "Per-file rule visit"). |
| Literal has no matching edge in `imports[]` | Silent skip. |
| `kind: "unresolved"` | Per `unresolved` option. |
| Autofix produces an identical specifier | No fix emitted. |

---

## Testing strategy

Three layers:

### Layer 1 — `RuleTester` against committed fixtures

Each test case sets `filename` to a real file inside `packages/eslint-plugin/__fixtures__/<scenario>/` and asserts on the rule's `valid` / `invalid` output. Fixtures are tiny real workspaces (5–15 files) so the napi `Soll` constructor and `getGraph` execute against actual content.

| Fixture | Scenario covered |
|---|---|
| `__fixtures__/basic/` | Sibling and cross-package imports, simple autofix happy path. |
| `__fixtures__/already-correct/` | Files using `-/...` correctly — no fix emitted. |
| `__fixtures__/external/` | Import of a package present in `node_modules/` — left alone. |
| `__fixtures__/unresolved/` | Specifier pointing at a missing file; one `valid` test under `unresolved: "skip"`, one `invalid` test under `unresolved: "report"`. |
| `__fixtures__/cjs/` | `.cjs` file using `require("./helper")` — autofix to prefixed form. |
| `__fixtures__/dynamic/` | `import("./helper")` (autofixed) and `import(varName)` (skipped). |
| `__fixtures__/custom-prefix/` | Same shape as `basic/` but rule option `prefix: "~/"`; fixes use `~/`. |
| `__fixtures__/workspace-package-name/` | Literal is a workspace package's npm name (`@scope/name`) but resolves to a file in another workspace package — rewritten to the prefix form. |

For each `invalid` case, the test asserts the exact `output` string (including quote-style preservation) so the autofix surface is locked.

### Layer 2 — Plugin smoke test

A single end-to-end test that programmatically instantiates ESLint's `new ESLint({ ... })` API, points it at one of the fixtures via flat-config, calls `lintFiles`, and asserts the message count plus the autofix output for one or two representative files. Catches plugin loader, config resolution, and napi binary loading from the test process's resolution scope.

### Layer 3 — Dogfood test on the soll repo

A CI step runs ESLint with the plugin against the soll workspace (`packages/`, `crates/napi/`, `sites/`, `.github/actions/`). Pre-existing relative imports — e.g. `packages/playwright/src/fixture.ts:13`, `packages/turbopack/src/scanner.ts:11`, the `../../../../crates/napi/...` test-file imports under `packages/{vite,webpack,turbopack}/src/__tests__/` — get autofixed in the same PR that lands the plugin. Subsequent CI fails on regressions.

### Out of scope for tests

- Performance benchmarks (per the perf assumption).
- Cross-platform binary loading (CI matrix already covers it for `@marginallyuseful/soll-native`; the plugin inherits).

---

## Open questions

None at design time. Implementation may surface specifics:

- Whether `RuleTester`'s built-in mechanism for setting `filename` and a real `cwd` is sufficient, or whether each fixture needs a full ESLint flat-config block. Resolved during planning.
- Whether the `recommended` config should pin `unresolved: "report"` (more strict) or stay with the silent default. Default chosen: silent. Reviewable during dogfood pass.

---

## Forward look

After v1 lands, candidate rules to consider next (out of scope for this spec):

- `no-circular-imports` — uses `getGraph` to detect cycles in the file→file graph.
- `no-orphans` — flags files with no incoming edges and no `bun_config` annotation (i.e. dead code).
- `no-cross-tier-imports` — enforces a layer/tier policy via annotations.
