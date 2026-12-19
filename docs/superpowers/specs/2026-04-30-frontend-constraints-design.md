# Frontend Constraints

## Goal

Establish a small set of opinionated, mechanically-enforceable structural constraints across the JavaScript/TypeScript surface of the repo, so the codebase stays scalable: predictable file layout, granular cache/affected-set invalidation, no hidden indirection, no drift back into ad-hoc patterns. The constraints favour discipline over cleverness; the validators favour visibility over leniency.

The work is split into three concerns:
1. **Rules** — what we enforce.
2. **Validators** — how we enforce them.
3. **Migration** — how we get the existing codebase into compliance, rule by rule.

## Scope

**In scope (rules apply):**
- `packages/*/src/**/*.{ts,tsx}`
- `packages/*/test/**/*.{ts,tsx}`
- `sites/landing/src/**/*.{ts,tsx}`
- `sites/landing/test/**/*.{ts,tsx}`
- `package.json` files at the workspace root and inside every workspace package (R9 only)

**Out of scope:**
- `crates/*` (Rust workspace; `crates/napi` source files are referenced via `-/` imports but their own contents are not constrained here)
- `spikes/` (exploratory; throwaway by definition)
- `scripts/` (build/dev tooling)
- `.github/actions/*` (vendored sub-projects)
- Package-root config files (`next.config.ts`, `playwright.config.ts`, `tailwind.config.ts`, `postcss.config.mjs`, `bunfig.toml`, etc.)
- `<package>/generated/**` (generated code; future, see Edge Cases)
- `node_modules/`, `dist/`, build outputs

`.mts`, `.mjs`, `.cjs` are not in scope; the only such package today is `packages/build-tools/`, a published shim.

## The 10 Rules

| ID | Rule | Test files? | Validator |
|----|------|-------------|-----------|
| R1 | Exactly one **runtime** export per file. If named, the identifier matches the basename. Default exports allowed. Co-located `type`/`interface` exports unrestricted. | exempt | ESLint |
| R3 | Banned basenames: `index`, `types`, `utils`, `helpers`, `constants` (extension-agnostic). | yes | ESLint |
| R4 | All in-repo imports use `-/<repo-relative-path>` form, including the `.ts`/`.tsx` extension. No relative (`./`, `../`), no bare workspace package names for in-repo targets. External npm imports unchanged. | yes | ESLint |
| R5 | TypeScript `isolatedDeclarations: true` set in `tsconfig.base.json`. | yes | tsc |
| R6 | Globally unique basenames within scope (extension-insensitive). | yes | script |
| R7 | No `export … from …` re-exports. | yes | ESLint |
| R8 | No dependency cycles in the import graph. | yes | existing tooling (no new validator) |
| R9 | No `resolutions` or `overrides` in any `package.json` (root or per-package). | n/a | script |
| R10 | Co-located styles: no per-component `.css`/`.scss`/`.module.*` files; no per-component theme tokens in the Tailwind theme (whether declared via `tailwind.config.ts` `theme.extend` or via a CSS `@theme` block). Only app-wide tokens permitted. | n/a | ESLint + script |
| R11 | Test files live in `test/` (sibling of `src/`), mirroring `src/` structure. `src/__tests__/` and co-located `*.test.ts(x)` forbidden. | (defines test files) | script |

(R2 — "no default exports" — was considered and dropped: R1 already enforces "one export," and disallowing default exports would conflict with framework contracts (Next.js `page.tsx` etc.) for no real benefit. ID kept reserved to preserve numbering in conversation; do not reuse.)

### Definitional notes

- **"Basename"** = filename minus the final extension and minus the `.test` suffix when present. So `Button.tsx` → `Button`, `Button.test.ts` → `Button.test`. Under R6, `Button.tsx` and `Button.ts` collide (same basename `Button`); `Button.tsx` and `Button.test.ts` differ.
- **"Test file"** = a file matching `**/test/**/*.test.{ts,tsx}`. Other files inside `test/` (e.g. fixtures under `test/fixtures/`) are not test files for the purpose of R1 exemption; they obey all rules including R1.
- **"Runtime export"** under R1 means anything that emits JS at runtime: `function`, `const`, `let`, `class`, `enum` (non-const). `type`/`interface` and `const enum` (erased) do not count.
- **R4 "in-repo target"** = any path that resolves under the repo root via the `-/*` path mapping. External targets (npm packages) are imported by their bare specifier as today.

### Examples

R1 named:
```ts
// packages/jest/src/sequencer.ts
export interface SequencerOptions { ... }     // co-located type — allowed
export class Sequencer { ... }                // single runtime export, name = basename
```

R1 default (Next.js framework file):
```tsx
// sites/landing/src/app/page.tsx
export default function Page() { ... }        // single runtime export (default) — allowed
```

R4:
```ts
import { Foo } from "-/packages/jest/src/foo.ts";       // ✓
import { Foo } from "./foo";                              // ✗ relative
import { Foo } from "@marginallyuseful/soll-jest/foo";    // ✗ bare workspace name (in-repo)
import * as React from "react";                           // ✓ external
```

## Validator Architecture

Three validators. None depend on each other; rules can be developed and landed in any order (see Migration).

### 1. `packages/eslint-plugin-soll/`

Workspace-internal ESLint plugin (not published). Layout:

```
packages/eslint-plugin-soll/
  src/
    plugin.ts                       # registers all rules
    rules/
      single-named-export.ts        # R1
      banned-basename.ts            # R3
      repo-root-import.ts           # R4
      no-re-export.ts               # R7
      no-component-css.ts           # R10 (lint side: bans .css imports next to components)
  test/
    rules/
      single-named-export.test.ts
      banned-basename.test.ts
      repo-root-import.test.ts
      no-re-export.test.ts
      no-component-css.test.ts
```

Each rule self-contained, tested with `RuleTester` fixtures. Plugin wired via flat config in a new `eslint.config.ts` at the repo root that points ESLint at the in-scope tree.

### 2. `scripts/check-*.ts`

Cross-file and out-of-file rules as Bun scripts:

```
scripts/
  check-globally-unique-basenames.ts  # R6
  check-no-resolutions.ts             # R9
  check-test-layout.ts                # R11
  check-tailwind-theme.ts             # R10 (theme-audit side: bans component-specific tokens)
  check-escapes.ts                    # lists active escape hatches across the repo
```

Each script:
- Parameterised scope (defaults to in-scope tree, overrideable via `--root` / `--include` / `--exclude`).
- Human-readable stdout report.
- `--json` for machine output.
- Exit code 0 on pass, 1 on violation.
- Self-contained (no shared library beyond `scripts/` helpers).

### 3. `tsc`

R5 (`isolatedDeclarations`) enforced by setting the flag in `tsconfig.base.json`. No new tooling; existing per-package `typecheck` scripts catch violations.

### Wiring

| Surface | What runs |
|---|---|
| IDE | ESLint plugin (live), tsc (live) |
| `bun run lint` (new root script) | ESLint across in-scope tree |
| `bun run check` (new root script) | all `scripts/check-*.ts` in parallel |
| `bun run typecheck` (existing) | tsc per package |
| `cargo xtask verify` (JS lane) | `format:check` → `build` → `typecheck` → `lint` → `check` → `test` |
| Pre-commit hook | `bun run lint --cache` + `bun run typecheck` (fast subset only) |
| CI | full `cargo xtask verify` |

R8 (cycles) is enforced by existing tooling already in place; this work does not introduce a new validator for it. The exact entry point will be confirmed during implementation and wired into `bun run check` for visibility.

## Migration Plan

Rule-by-rule. Each row is a separate landing — create the validator, migrate the codebase to be green, turn on enforcement, merge. Validator and migration can be split into two PRs per rule if it helps review. Order is chosen so each rule's prerequisites are already in place when its turn comes.

| Step | Rule | Validator | Migration |
|---|---|---|---|
| 1 | R9 | `check-no-resolutions.ts` (~30 LOC) | Audit all `package.json` files; remove any `resolutions`/`overrides` blocks. |
| 2 | R5 | `isolatedDeclarations: true` in `tsconfig.base.json` | Add explicit return type annotations to every exported value across the in-scope tree. Sizing unknown until flag is flipped — see Edge Cases. |
| 3 | R11 | `check-test-layout.ts` | Move `packages/*/src/__tests__/*` and any co-located `*.test.ts(x)` from `src/` to `test/`, mirroring `src/` structure. Update jest/vitest configs to point at `test/`. |
| 4 | R4 | `repo-root-import` ESLint rule | Codemod: rewrite all relative + bare-internal imports to `-/<path>.ts(x)` form, including extension. The ~23 files already using `-/` are reference. The 35 `.tsx` files in `sites/landing/` are the largest single chunk. |
| 5 | R3 | `banned-basename` ESLint rule | Rename violating files (`packages/jest/src/index.ts` and any others). Importers update mechanically because R4 is in place. |
| 6 | R7 | `no-re-export` ESLint rule | Find any `export … from …` re-exports; inline at consumer sites or convert to a regular export. |
| 7 | R1 | `single-named-export` ESLint rule | Split files with multiple value exports into one file each. Where a file has one export but the name doesn't match its basename, rename either the file or the export. Largest landing — forces real factoring. |
| 8 | R6 | `check-globally-unique-basenames.ts` | Rename remaining basename collisions. Most are resolved as a side-effect of R1's renames. |
| 9 | R10 | `no-component-css` ESLint rule + `check-tailwind-theme.ts` | Audit `globals.css` and tailwind theme config for component-specific tokens; inline any to component arbitraries. Audit for any per-component `.css` imports (none expected today; rule is forward-looking). |

R8 (cycles) is not in this migration plan — already enforced.

Once all 9 steps are complete, the repo is in compliance and all validators are running on every CI build.

## Escape Hatches

Each rule supports an escape hatch via a comment annotation. Format: `// soll-allow:R<n> <reason>`. The reason string is mandatory and non-empty.

Two scopes, depending on the validator and where the comment appears:

- **Line-level (ESLint rules):** a `// soll-allow:R<n> <reason>` comment placed on the line immediately above an offending statement disables the corresponding rule for that statement (analogous to `eslint-disable-next-line`).
  ```ts
  // soll-allow:R4 importing fixture path that doesn't fit -/ form
  import { foo } from "../fixtures/legacy.ts";
  ```
- **File-level (cross-file scripts):** a `// soll-allow:R<n> <reason>` comment placed at the top of a file (before any imports/exports) exempts that file from the named cross-file rule.

A separate `scripts/check-escapes.ts` lists every active escape across the repo with file path, rule ID, and reason. CI runs this informationally (does not fail the build); the output is reviewed periodically. Escape hatches are not banned — they are made noisy.

## Edge Cases

### `isolatedDeclarations` migration sizing

The number of annotation sites is unknown until the flag is flipped. Mitigation: turn it on in a throwaway branch first, count violations. If the count is large (say >200 sites), split step 2 into per-package PRs (one PR per package, each landing R5 for that package only via per-package tsconfig override) instead of one repo-wide PR. The final state is still R5 set in `tsconfig.base.json` repo-wide.

### Test fixtures

Fixture files used by tests live under `test/fixtures/` next to the tests that use them. Two cases:

- **`.ts` fixtures** (sample data exposed as a named export) are in scope. They are not test files; the R1 exemption does not apply. They obey R1 (one named export matching basename) and every other rule. This deliberately discourages "kitchen sink" fixtures and forces fixtures to be small and named.
- **`.json` / non-`.ts` fixtures** are out of scope by file extension and unconstrained.

### Generated code

Generated files live under `<package>/generated/` and are out of scope for all rules. Today no in-scope package generates code; this convention is forward-looking. If a generator is added later, its output goes to `generated/`, never to `src/`.

### Framework files (Next.js App Router)

`page.tsx`, `layout.tsx`, `route.ts`, `error.tsx`, `not-found.tsx`, `loading.tsx`, `template.tsx`, `default.tsx`, `global-error.tsx` and `middleware.ts` use default exports as a framework contract. R1 allows default exports, so no exception is needed; these files are in compliance by design.

### `crates/napi` imports from in-scope files

In-scope files import from `crates/napi/src/*.ts` (the napi-rs JS bindings). `crates/napi` is out of scope for these rules but the `-/` form (`-/crates/napi/src/index.ts`) is the import path — that's R4-compliant. Out-of-scope files have no constraint on their own structure.

## Out of Scope (Future)

The following are deliberately not in this work; they are listed so future readers know the boundary.

- Constraints on `crates/*` (Rust source).
- Constraints on `spikes/`, `scripts/`, `.github/actions/`.
- Constraints on `.mts`/`.mjs`/`.cjs` files (build-tools shim).
- A new cycle-detection validator for R8 (existing tooling reused).
- Banning specific runtime patterns (e.g., `as any`, `eval`) — orthogonal to scaling discipline.
- Style/formatting rules — handled by `oxfmt`, separate concern.
- API surface rules beyond R7 (e.g., size limits on the `exports` field, etc.).

## Acceptance

The work is complete when:
- All 10 rules have an active validator running in CI. R8 reuses existing tooling, which is wired into `bun run check` for visibility; the other 9 rules ship new validators per this spec.
- The in-scope tree is green against all validators with no escape hatches blocking the migration.
- `cargo xtask verify`'s JS lane includes `lint` and `check` steps.
- Pre-commit hook runs `lint --cache` + `typecheck`.
- A README in `packages/eslint-plugin-soll/` documents each rule with one paragraph and a code example.
