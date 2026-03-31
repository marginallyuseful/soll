# Feature Brief: OSS Integration Testing for @filescope/jest

## Context

`@filescope/jest` has solid unit tests covering its pure-logic modules
(`file-granularity.ts`, `symbol-granularity.ts`) but no end-to-end integration
tests that exercise the full stack against real TypeScript codebases.  The
existing Rust-layer OSS suite (`crates/integration-tests/`) validates that the
graph engine resolves imports correctly — it says nothing about whether the Jest
adapter delivers correct `testPathPattern` / `testNamePattern` output for the
kinds of changes developers actually make.

This brief defines the test harness and the change scenario matrix for a new
integration test suite that closes that gap.

---

## Goals

1. Verify that `getAffectedTests()` (and transitively `buildGraph()` via the
   napi bindings) returns **no false negatives** — every test that should run
   does run.
2. Verify **pruning efficiency** — unrelated tests are excluded; the affected
   fraction matches expectations.
3. Stress-test both **file** and **symbol** granularity modes.
4. Cover the structural variety present in real codebases: single-package
   repos, small and large pnpm/yarn workspaces, repos with tsconfig `paths`,
   barrel-heavy re-export patterns, and cross-package dependencies.

---

## Candidate OSS Repositories

All repos must use **Jest** as their test runner and be written in TypeScript.
Pin each to a specific commit SHA before landing tests (same pattern as the
Rust OSS suite).

| Repo | Why | Structure | Test count (approx) |
|------|-----|-----------|---------------------|
| `jestjs/jest` | Meta: Jest testing itself. Yarn workspaces, 50+ packages, rich inter-package deps, `.ts` throughout. | Large monorepo | ~2 000 |
| `vercel/swr` | Single-package library with many focused unit tests. Straightforward graph; ideal baseline. | Single package | ~200 |
| `prisma/prisma` | Complex pnpm monorepo, deep transitive deps between engine/client/CLI packages, heavy use of `import type`. | Large monorepo | ~1 500 |
| `testing-library/react-testing-library` | Minimal surface area. Almost every source file has a 1:1 test file — great for pruning ratio assertions. | Single package | ~50 |
| `microsoft/fluentui` | Massive Beachball monorepo, tsconfig `paths` everywhere, intra-package barrel imports, some packages have hundreds of test files. | XL monorepo | ~5 000+ |

> **Audit note:** Verify test runner before pinning.  Check `package.json`
> `scripts.test` and `jest.config.*` presence.  `react-router` and `trpc`
> (already in the Rust suite) switched to Vitest — do not include them here.

---

## Test Harness Design

The harness mirrors the Rust `RepoFixture` / `RepoSpec` pattern but lives in
TypeScript (Node.js test file, Jest or node:test).

### Fixture lifecycle

```
ensureClone(repo)           // blobless clone to tests/.repo-cache/<name>/
applyPatch(repo, scenario)  // write file content changes (no git commit needed)
result = getAffectedTests({ root, include, changedFiles, granularity })
assertScenario(result, scenario.expect)
revertPatch(repo, scenario) // restore originals so next scenario is clean
```

`changedFiles` is passed explicitly per scenario — the harness does **not**
rely on `git status` (that is tested separately in `git.test.ts`).  This keeps
scenarios hermetic and fast.

### Assertion helpers

```ts
assertContainsAll(result.affectedTestFiles, scenario.expect.mustInclude)
assertExcludesAll(result.affectedTestFiles, scenario.expect.mustExclude)
assertAffectedFraction(result, scenario.expect.maxFraction)
assertSkippedAtLeast(result, scenario.expect.minSkipped)
```

For symbol granularity:

```ts
assertTestCasesContain(result.affectedTestCases, scenario.expect.mustIncludeCase)
assertTestCasesExclude(result.affectedTestCases, scenario.expect.mustExcludeCase)
```

---

## Change Scenario Matrix

Each scenario is identified as `SC-<category>-<n>`.  Categories:

- **L** — Leaf change (narrow scope)
- **M** — Mid-tree change (moderate scope)
- **W** — Wide change (barrel / shared config)
- **Z** — Zero-impact change (nothing should run)
- **X** — Cross-package change (monorepo)
- **S** — Symbol granularity
- **E** — Edge cases

---

### Category L — Leaf changes (narrow scope)

**SC-L-01: Change a pure leaf utility**

- Repo: `swr`
- Changed file: a helper with no further dependencies (e.g. a small format or
  equality utility)
- Expected: only test files that directly import that helper are included
- Assertions: `affectedTestFiles.length < 5`; all expected test files present;
  `skipped > totalTestCount * 0.8`
- Why: validates that the graph does not over-expand for isolated changes

**SC-L-02: Change a test file directly**

- Repo: `swr` or `react-testing-library`
- Changed file: `src/__tests__/useSWR.basic.test.ts` (or equivalent)
- Expected: exactly that one test file in the result
- Assertions: `affectedTestFiles === [changedFile]`; `skipped === total - 1`
- Why: test files that import themselves should only trigger themselves

**SC-L-03: Add a new source file (untracked, not yet imported)**

- Repo: `swr`
- Changed file: newly written `src/newUtil.ts` — no other file imports it
- Expected: zero affected test files
- Assertions: `affectedTestFiles.length === 0`; `testPathPattern === ""`
- Why: confirms that unreferenced new files do not spuriously expand the set

---

### Category M — Mid-tree changes (moderate scope)

**SC-M-01: Change a module imported by several (not all) test files**

- Repo: `swr`
- Changed file: a module depended on by ~20-40% of tests
- Expected: only the importing test files
- Assertions: `0.1 < affectedFraction < 0.5`; named test files are present;
  at least one test file that does NOT import the module is absent
- Why: core correctness check for transitive reachability

**SC-M-02: Change a type-only file**

- Repo: `prisma` or `jestjs/jest`
- Changed file: a `.ts` file that exports only interfaces/types, no values
- Expected: test files that `import type` from it are included
- Assertions: known type-importing test is in the result
- Why: `import type` edges must be tracked (types affect symbol resolution
  even if they have no runtime cost)

**SC-M-03: Deep transitive change (3+ hops)**

- Repo: `jestjs/jest`
- Changed file: a low-level utility 3+ import hops away from a test file
- Expected: the distant test files are included (full transitive closure)
- Assertions: the test file that is 3 hops away is present; files on
  unrelated branches are absent
- Why: validates that `AffectedSet.compute` walks the full reverse
  dependency graph, not just direct importers

**SC-M-04: Change a `__mocks__` file**

- Repo: `jestjs/jest`
- Changed file: a manual mock under `__mocks__/`
- Expected: test files that use that mock (i.e. import the mocked module)
  are included
- Assertions: known consumer tests are included; unrelated tests are absent
- Why: mock files participate in the import graph; changing them can break
  tests that depend on the mock's shape

---

### Category W — Wide changes (barrel / shared config)

**SC-W-01: Change a package `index.ts` barrel**

- Repo: `jestjs/jest` or `prisma`
- Changed file: `packages/jest-circus/src/index.ts`
- Expected: all tests that import from `jest-circus` (the package root) are
  included; the affected fraction should be bounded but potentially large
- Assertions: `affectedFraction > 0.1`; all known direct consumer test
  files present
- Why: barrel changes are a common real-world scenario; the system must not
  under-include

**SC-W-02: Change a widely-imported constants/config file**

- Repo: `jestjs/jest`
- Changed file: a central constants file imported by most packages (e.g.
  shared error codes, version strings)
- Expected: affected fraction is high (≥50%); result must not be empty
- Assertions: `affectedFraction >= 0.5`; spot-check that known consumer
  tests appear
- Why: validates that high-fanout changes correctly expand to a large
  affected set rather than silently under-including

**SC-W-03: Multiple unrelated files changed simultaneously**

- Repo: `jestjs/jest`
- Changed files: two utilities from different, unconnected sub-graphs
- Expected: union of both affected sets, with no extra tests beyond what
  each individual change would produce
- Assertions:
  `result ⊇ affectedBy(file1) ∪ affectedBy(file2)`
  `result ⊆ affectedBy(file1) ∪ affectedBy(file2) ∪ small_margin`
- Why: multi-file change is the common CI case; deduplication and union
  must be correct

---

### Category Z — Zero-impact changes (nothing should run)

**SC-Z-01: Change a Markdown file**

- Repo: any
- Changed file: `README.md` or `CONTRIBUTING.md`
- Expected: `affectedTestFiles === []`; `testPathPattern === ""`
- Why: non-source files must never trigger test runs

**SC-Z-02: Change `package.json` (non-source)**

- Repo: `swr`
- Changed file: `package.json` (version bump, script change)
- Expected: zero affected tests
- Assertions: same as SC-Z-01
- Why: `package.json` is not part of the TypeScript import graph

**SC-Z-03: Change a source file in a package that has no tests**

- Repo: `prisma` or `jestjs/jest`
- Changed file: a source file in a tooling-only package that has no test
  files
- Expected: zero affected tests (no test files in the reverse-dependency
  subtree)
- Assertions: `affectedTestFiles === []`
- Why: a valid non-test package change should produce an empty result, not
  trigger all tests as a fallback

---

### Category X — Cross-package changes (monorepo)

**SC-X-01: Change a shared utility package depended on by multiple packages**

- Repo: `jestjs/jest`
- Changed file: something in `packages/jest-util/src/` (depended on by
  `jest-core`, `jest-cli`, `jest-circus`, etc.)
- Expected: tests from all depending packages are included
- Assertions: test files from ≥3 distinct packages appear; `affectedFraction`
  is bounded (e.g. < 0.8)
- Why: cross-package import graph traversal is the key monorepo value
  proposition

**SC-X-02: Change a leaf package (nothing else depends on it)**

- Repo: `jestjs/jest`
- Changed file: source in a package with no reverse dependencies
- Expected: only tests in that package run; tests in all other packages are
  excluded
- Assertions: `affectedTestFiles` are all under the same package directory;
  `skipped > totalTestCount * 0.7`
- Why: validates that package isolation works — a change in a leaf does not
  fan out

**SC-X-03: Change a source file in package A that is re-exported through
package B into package C's tests**

- Repo: `prisma` or `jestjs/jest`
- Changed file: deep internal file in package A
- Expected: tests in package C (which imports A via B) are included
- Assertions: package C's test file appears; only packages on the A→B→C
  path are included
- Why: multi-hop cross-package resolution (re-export chains) must propagate
  the affected set through intermediate barrel packages

---

### Category S — Symbol granularity

All symbol scenarios use `granularity: 'symbol'` and assert on
`affectedTestCases`.

**SC-S-01: Change a single named export function**

- Repo: `swr` or `react-testing-library`
- Changed file: source file exporting `function formatKey(...)`
- Expected: only test cases whose name contains a known test that calls
  `formatKey` appear in `affectedTestCases`; test cases for unrelated
  functions in the same file are excluded
- Assertions: known test case name in `affectedTestCases`; another test
  case from the same test file but for a different function is absent
- Why: symbol mode's primary value — skip test cases within an affected
  file that don't exercise the changed symbol

**SC-S-02: Change multiple exports in the same file**

- Repo: `swr`
- Changed file: source file exporting two functions `A` and `B`
- Expected: test cases for `A` and test cases for `B` both appear; test
  cases for unrelated functions in the same test file are absent
- Assertions: cases from both test blocks are present; `testNamePattern`
  matches both
- Why: multi-symbol changes produce the correct union of test cases

**SC-S-03: Change a re-exported symbol (barrel → consumer)**

- Repo: `jestjs/jest`
- Changed file: source file; its export is re-exported through an index barrel
- Expected: test cases that use the symbol (imported via the barrel) are
  included
- Assertions: test cases found even though the test imports from the
  barrel path, not the source path
- Why: symbol tracking must survive re-export hops

**SC-S-04: Change a default export**

- Repo: any
- Changed file: source file with only a `export default` value
- Expected: falls back to file-level (the whole test file runs) because
  default exports cannot be reliably matched to test case names
- Assertions: `affectedTestCases` is empty or undefined;
  `affectedTestFiles` contains the test file; `testNamePattern` is unset
- Why: documents and validates the safe fallback for ambiguous symbol shapes

---

### Category E — Edge cases

**SC-E-01: Change a Jest `setupFilesAfterFramework` / setup file**

- Repo: `jestjs/jest` or `swr`
- Changed file: the file referenced by `setupFilesAfterFramework` in
  `jest.config.ts`
- Expected: all test files are affected (setup affects every test)
- Assertions: `affectedFraction ≈ 1.0`
- Why: a setup file forms an implicit dependency to every test; the graph
  must represent this edge or documentation must explain the fallback

**SC-E-02: Change a file that is only imported in `jest.config.ts`**

- Repo: `jestjs/jest`
- Changed file: a utility imported by `jest.config.ts` but not by any
  source file
- Expected: depends on whether `jest.config.ts` is in the include set;
  if it is not, zero tests are affected; if it is, all tests may be affected
- Assertions: document the expected behaviour and assert it consistently
- Why: config-only imports are an ambiguous boundary case

**SC-E-03: Rename a file (delete + add)**

- Repo: `swr`
- Changed files: `[oldPath, newPath]` (old file removed, new file added)
- Expected: tests that imported the old path are affected; the new file
  is treated as an addition with no importers → zero additional tests
- Assertions: tests importing the old path are included; no phantom
  expansion from the new path
- Why: renames are common refactors; the system must not over-expand

**SC-E-04: Large repo, zero changed files**

- Repo: `jestjs/jest` (all packages)
- Changed files: `[]` (empty)
- Expected: `affectedTestFiles === []`; `testPathPattern === ""`
- Assertions: result is empty and fast (< 500ms)
- Why: empty change set must not fall through to a "run everything" default

**SC-E-05: `--all` bypass flag respected**

- This is exercised at the sequencer/watch-plugin unit level, not the OSS
  integration level.  Include a note in the OSS suite that bypass flags are
  unit-tested and do not need OSS coverage.

---

## Acceptance Criteria (per scenario)

| Criterion | Requirement |
|-----------|-------------|
| No false negatives | Every test in `mustInclude` is present in the result |
| Correct exclusions | Every path in `mustExclude` is absent from the result |
| Pruning efficiency | `affectedFraction ≤ maxFraction` where specified |
| Speed | `getAffectedTests()` completes in < 5 seconds per scenario |
| Determinism | Running the same scenario twice produces identical output |

---

## Implementation Notes

- Keep the harness in `packages/jest/src/__tests__/oss/` so it sits alongside
  the unit tests and can be run with the same `jest` invocation.
- Mark all OSS tests with `@group oss` and `.skip` them by default; run with
  `jest --testNamePattern oss` or a dedicated `test:oss` npm script.
- Cache strategy: identical to the Rust suite — blobless clone to
  `packages/jest/tests/.repo-cache/`, `.gitignore`'d, reused across runs.
- The harness must call the real `getAffectedTests()` with real napi bindings
  (not mocked); the point of these tests is to exercise the full stack.
- Consider a lightweight `pinned-repos.ts` constant file (mirrors
  `crates/integration-tests/src/repos.rs`) for commit SHA management.
