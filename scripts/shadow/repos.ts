/**
 * Curated OSS monorepo registry for soundness shadow validation.
 *
 * This registry encodes the 5 vetted repositories used in the shadow
 * experiment, each pinned to a specific commit and pre-screened for
 * reproducible test execution. The corpus is 4 messy repos (stressing
 * soll's resolver with decorator DI, conditional exports, barrels, and
 * mixed ESM/CJS) and 1 clean contrast repo.
 *
 * **Install quirks per repo:**
 * - **nest**: operator runs `npm ci --legacy-peer-deps` (npm 11 peer
 *   conflicts; commit pinned to release tag v11.1.27 with synced lockfile)
 *   AND adds the reporter with `npm i -D mocha-junit-reporter --legacy-peer-deps`
 *   before the suiteCommand. JUnit emitted via mocha-junit-reporter
 *   (which records the source file on `<testsuite file="...">`, enabling
 *   file-granular attribution).
 * - **effect**: `corepack pnpm install --frozen-lockfile` (pnpm@10.17.1).
 *   No build needed.
 * - **vite**: `corepack pnpm install --frozen-lockfile` (pnpm@10.34.4),
 *   then the suiteCommand's `pnpm --filter vite build` is required because
 *   vitest dogfoods vite's own dist.
 * - **vue**: `corepack pnpm install --frozen-lockfile` (pnpm@11.9.0).
 *   No build needed.
 * - **trpc**: `corepack pnpm install --frozen-lockfile` (pnpm@10.33.1).
 *   No build needed.
 *
 * **Corpus**: 4 messy + 1 clean (>=3 messy per the brief). Messy repos
 * stress soll's resolver; trpc is the clean contrast.
 */

import type { GroundTruthSource } from "./types.ts";

/**
 * A historical test-setup era for a repo. Commits whose committer date is
 * strictly BEFORE `until` (ISO 8601 date) use this era's config instead of the
 * repo's current top-level config. Eras are matched oldest-first.
 */
export interface TestSetupEra {
  name: string;
  until: string;
  suiteCommand: string;
  reportGlob: string;
  testFileGlob: string;
  reportFormat: "junit" | "tap";
  /**
   * The repo-relative directory that this era's JUnit file paths are resolved
   * against (e.g. "packages/server" when jest runs inside that directory).
   * Default (undefined) = repo root.
   *
   * Why: Some test runners emit paths relative to their working directory, not
   * the repo root. This field enables mapping those paths back to repo-relative
   * IDs for soundness comparison.
   */
  reportBaseDir?: string;
  /**
   * Informational reference to the Node.js version required for this era.
   * NOT enforced by the harness — the operator must ensure the correct Node
   * version is active before replaying commits from this era.
   */
  nodeVersion?: string;
}

export interface RepoConfig {
  name: string;
  url: string;
  commit: string;
  messy: boolean;
  reportFormat: "junit" | "tap";
  suiteCommand: string;
  reportGlob: string;
  testFileGlob: string;
  sources: GroundTruthSource[];
  priorEras?: TestSetupEra[];
  /**
   * Exact name (case-insensitive) of the GitHub Actions workflow that runs this
   * repo's unit-test suite, for red-CI mining via `selectRedCandidates`. Set it
   * when the workflow name doesn't match the default `/test|ci|check|unit|e2e/`
   * heuristic, or when that heuristic over-matches a sibling workflow. trpc's
   * test suite runs in a workflow literally named "main" (its lint workflow
   * "autofix.ci" spuriously matches /ci/), so the miner needs the exact name.
   */
  testWorkflow?: string;
}

export const REPOS: RepoConfig[] = [
  {
    name: "nest",
    url: "https://github.com/nestjs/nest.git",
    commit: "660a1249e32e7701cdd7e5ccb20b7f695e721bce",
    messy: true,
    reportFormat: "junit",
    suiteCommand:
      'node --loader ts-node/esm ./node_modules/mocha/bin/mocha.js --reporter mocha-junit-reporter --reporter-options mochaFile=shadow-report.xml "packages/**/*.spec.ts"',
    reportGlob: "shadow-report.xml",
    testFileGlob: "packages/**/*.spec.ts",
    // SHADOW-009 full-span: nest is mocha throughout (since 2017). The pin uses the
    // ts-node/esm loader (works ~2024+); older commits use the repo's native mocha
    // (.mocharc + ts-node/register + tsconfig-paths). This priorEra runs the native
    // mocha under Node 16 with per-checkout npm ci. Node-16 install works back to
    // ~2021; older (node 8-12) is below the toolchain floor.
    priorEras: [
      {
        name: "mocha-native",
        until: "2024-01-01",
        suiteCommand:
          'npm ci --legacy-peer-deps > /dev/null 2>&1 && npm i -D mocha-junit-reporter --legacy-peer-deps > /dev/null 2>&1 && ./node_modules/.bin/mocha --reporter mocha-junit-reporter --reporter-options mochaFile=shadow-report.xml "packages/**/*.spec.ts"',
        reportGlob: "shadow-report.xml",
        testFileGlob: "packages/**/*.spec.ts",
        reportFormat: "junit",
        nodeVersion: "16",
      },
    ],
    // SHADOW-009: red-ci dropped for nest. Its test suite runs on CircleCI
    // (.circleci/config.yml: `npm run test`), not GitHub Actions — GH only hosts
    // CodeQL/Dependabot/Copilot. The gh-based selectRedCandidates miner cannot
    // reach CircleCI failures, so replay is the only obtainable source here.
    sources: ["replay"],
  },
  {
    name: "effect",
    url: "https://github.com/Effect-TS/effect.git",
    commit: "cfa2bbf7f290e88e2c57480eb9b2d7b058389cda",
    messy: true,
    reportFormat: "junit",
    // SHADOW-009: per-checkout install is REQUIRED for effect. Dependency-
    // restructuring commits (e.g. removing @opentelemetry/semantic-conventions)
    // fail spuriously when head's source runs against pinned node_modules — a
    // no-reinstall run produced a reproducible 38-flip cascade that vanished
    // (0 flips, sound) once deps were installed per ref.
    suiteCommand:
      "corepack pnpm install --frozen-lockfile --prefer-offline > /dev/null 2>&1 && corepack pnpm exec vitest run --reporter=junit --outputFile=shadow-report.xml",
    reportGlob: "shadow-report.xml",
    // effect nests packages two levels deep (packages/ai/ai,
    // packages/ai/amazon-bedrock, ...), so packages/*/test misses them. The
    // recursive glob matches all 667 JUnit files exactly (0 gaps/extra).
    testFileGlob: "packages/**/test/**/*.test.ts",
    sources: ["replay"],
  },
  {
    name: "vite",
    url: "https://github.com/vitejs/vite.git",
    commit: "869e8ead2eab03190435855ac39aa63de3d05526",
    messy: true,
    reportFormat: "junit",
    // SHADOW-009: root `test-unit` runs the whole workspace (create-vite etc.,
    // which need their own build and pollute the vite-only flip universe). Scope
    // vitest to packages/vite so JUnit matches testFileGlob exactly (58 files).
    // `--filter vite build` per checkout is required (vitest dogfoods vite's dist).
    // SHADOW-009 full-span: per-checkout install added so older vitest-era commits
    // (2022-05+, pnpm 7/8, run under Node 16) resolve their own deps. Recent commits
    // run under Node 24. jest era (2020-2022, Node 12) is below the toolchain floor.
    suiteCommand:
      "corepack pnpm install --frozen-lockfile > /dev/null 2>&1 && corepack pnpm --filter vite build && corepack pnpm exec vitest run packages/vite --reporter=junit --outputFile=shadow-report.xml",
    reportGlob: "shadow-report.xml",
    testFileGlob: "packages/vite/src/**/__tests__/**/*.spec.ts",
    sources: ["replay", "red-ci"],
  },
  {
    name: "vue",
    url: "https://github.com/vuejs/core.git",
    commit: "c0606e91798c8dca4f33d101e1dd836d672592c1",
    messy: true,
    reportFormat: "junit",
    // SHADOW-009: per-checkout install (lockfile drift across history) + glob
    // tightened to the packages the `unit` project actually runs. vue routes
    // vue/vue-compat/runtime-dom into a separate unit-jsdom project, so including
    // them would inflate totalTests and overstate pruning. Verified glob covers
    // all 149 JUnit classnames (0 missing); baseline green across 3 runs.
    suiteCommand:
      "corepack pnpm install --frozen-lockfile --prefer-offline > /dev/null 2>&1 && corepack pnpm exec vitest run --project unit --reporter=junit --outputFile=shadow-report.xml",
    reportGlob: "shadow-report.xml",
    testFileGlob:
      "packages/{compiler-core,compiler-dom,compiler-sfc,compiler-ssr,reactivity,runtime-core,runtime-test,server-renderer,shared}/__tests__/**/*.spec.ts",
    sources: ["replay"],
    // SHADOW-009 full-span eras (run under per-commit Node via picknode):
    //  - current (top-level): vitest --project unit (2025-03+, vitest 3.x)
    //  - vitest-config: vitest -c vitest.unit.config.ts (2023-01..2025-02, vitest 0.30-1.x)
    //  - jest: jest --filter scripts/filter-unit.js + jest-junit (pre 2023-01, Node >=16.5)
    priorEras: [
      {
        name: "jest",
        until: "2023-01-26",
        suiteCommand:
          "corepack pnpm install --frozen-lockfile > /dev/null 2>&1 && corepack pnpm add -Dw jest-junit > /dev/null 2>&1 && JEST_JUNIT_ADD_FILE_ATTRIBUTE=true corepack pnpm exec jest --filter ./scripts/filter-unit.js --reporters=default --reporters=jest-junit",
        reportGlob: "junit.xml",
        testFileGlob:
          "packages/{compiler-core,compiler-dom,compiler-sfc,compiler-ssr,reactivity,runtime-core,runtime-test,server-renderer,shared}/__tests__/**/*.spec.ts",
        reportFormat: "junit",
        nodeVersion: "16",
      },
      {
        name: "vitest-config",
        until: "2025-03-01",
        suiteCommand:
          "corepack pnpm install --frozen-lockfile > /dev/null 2>&1 && corepack pnpm exec vitest -c vitest.unit.config.ts run --reporter=junit --outputFile=shadow-report.xml",
        reportGlob: "shadow-report.xml",
        testFileGlob:
          "packages/{compiler-core,compiler-dom,compiler-sfc,compiler-ssr,reactivity,runtime-core,runtime-test,server-renderer,shared}/__tests__/**/*.spec.ts",
        reportFormat: "junit",
        nodeVersion: "16",
      },
    ],
  },
  {
    name: "trpc",
    url: "https://github.com/trpc/trpc.git",
    commit: "340811ba5320637fbaf48fccf3dbfdd258bd34db",
    messy: false,
    reportFormat: "junit",
    suiteCommand:
      "corepack pnpm install --frozen-lockfile --prefer-offline > /dev/null 2>&1 && corepack pnpm exec vitest run --reporter=junit --outputFile=shadow-report.xml",
    reportGlob: "shadow-report.xml",
    // Corrected during the SHADOW-009 pre-screen: trpc test files live under
    // packages/*/test, packages/*/src, and packages/tests — not just src. This
    // glob matches the exact JUnit classname universe (170 files) so the flip
    // set and the selected set are drawn from the same file namespace.
    testFileGlob: "packages/**/*.test.{ts,tsx}",
    // red-ci added during SHADOW-009: trpc's test workflow is named "main"
    // (the default /test|ci|.../ pattern doesn't match it and over-matches the
    // "autofix.ci" lint workflow). testWorkflow pins it so selectRedCandidates
    // mines the right workflow (F-1 harness follow-up, now implemented).
    sources: ["replay", "red-ci"],
    testWorkflow: "main",
    // SHADOW-009 full-span: trpc spans THREE tooling eras. Oldest-first,
    // resolveSetup picks the first era whose `until` postdates the commit:
    //  - yarn-jest   (repo birth 2020-07 .. 2022-09-24): yarn 1 workspace +
    //    jest 26 run from packages/server. Contradicts the earlier "pre-2022
    //    infeasible" note — jest 26 + yarn 1 install cleanly under Node 16
    //    with `--ignore-engines` (the Node-14 build wall only bites native
    //    addons we don't need). This is the deepest feasible floor.
    //  - jest        (2022-09-24 .. 2023-02-19): pnpm workspace + jest.
    //  - vitest      (2023-02-19 .. pin): top-level config below.
    priorEras: [
      {
        name: "yarn-jest",
        // yarn.lock was replaced by pnpm-lock.yaml on 2022-09-24; commits before
        // this used the yarn-1 workspace, so pnpm install would fail on them.
        until: "2022-09-24",
        // yarn 1 classic install of the whole workspace. Several env hacks make
        // legacy trpc build on this arch/runtime:
        //  - `PATH=$(mise where node@16)/bin:$PATH`: the harness runs suites in a
        //    LOGIN shell (`sh -lc`) which re-sources the profile and resets Node
        //    to the machine default (e.g. v25). 2022 trpc pins `engines.node
        //    ^14.0.0` and its nested preconstruct `yarn build` re-checks engines
        //    WITHOUT --ignore-engines, so a non-14 default aborts the install.
        //    Forcing Node 16 (the era runtime) onto PATH inside the command wins
        //    regardless of the login-shell reset. Requires mise (repo standard).
        //  - `YARN_IGNORE_ENGINES=1`: belt-and-suspenders so EVERY nested `yarn`
        //    (incl. the build postinstall) ignores the ^14 constraint under 16.
        //  - `--ignore-engines`: same, for the top-level install.
        //  - PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD / PUPPETEER_SKIP_DOWNLOAD: examples/
        //    run browser-download postinstalls that fail on this arch and abort
        //    the whole install (→ no node_modules → no junit); no-op them while
        //    keeping the preconstruct/lerna build that @trpc/* linking needs.
        // jest-junit is added into packages/server, then jest runs from there
        // (jest.config rootDir '../').
        suiteCommand:
          'export PATH="$(mise where node@16)/bin:$PATH" YARN_IGNORE_ENGINES=1 PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 PUPPETEER_SKIP_DOWNLOAD=1 && yarn install --frozen-lockfile --ignore-engines --network-timeout 600000 > /dev/null 2>&1 && yarn --cwd packages/server add -D jest-junit --ignore-engines > /dev/null 2>&1 && cd packages/server && JEST_JUNIT_ADD_FILE_ATTRIBUTE=true yarn jest --reporters=default --reporters=jest-junit',
        // jest-junit writes packages/server/junit.xml with file= paths relative to
        // packages/server (test/…, src/…) -> reportBaseDir maps them repo-relative.
        reportGlob: "packages/server/junit.xml",
        reportBaseDir: "packages/server",
        testFileGlob: "packages/{server,client}/**/*.test.{ts,tsx}",
        reportFormat: "junit",
        nodeVersion: "16",
      },
      {
        name: "jest",
        until: "2023-02-19",
        suiteCommand:
          "corepack pnpm install --frozen-lockfile > /dev/null 2>&1 && corepack pnpm --filter @trpc/server add -D jest-junit > /dev/null 2>&1 && JEST_JUNIT_ADD_FILE_ATTRIBUTE=true corepack pnpm --filter @trpc/server exec jest --reporters=default --reporters=jest-junit",
        // jest-junit writes to packages/server/junit.xml (its default) with file=
        // paths relative to packages/server (incl ../client escapes) -> reportBaseDir
        // resolves them repo-relative. Requires Node 16 (see nodeVersion).
        reportGlob: "packages/server/junit.xml",
        reportBaseDir: "packages/server",
        testFileGlob: "packages/{server,client}/**/*.test.{ts,tsx}",
        reportFormat: "junit",
        nodeVersion: "16",
      },
    ],
  },
];

/**
 * Resolved test-setup configuration for a specific commit.
 *
 * This is the shape returned by `resolveSetup` after selecting the appropriate
 * era-specific or top-level config.
 */
export interface ResolvedSetup {
  suiteCommand: string;
  reportGlob: string;
  testFileGlob: string;
  reportFormat: "junit" | "tap";
  reportBaseDir?: string;
}

/**
 * Resolve the test-setup config to use for a commit given its committer date.
 *
 * Returns the first priorEra (ascending `until`) whose `until` is AFTER the
 * commit date (i.e. commitDate < until); otherwise the repo's current top-level
 * config. commitDateIso is ISO 8601 (e.g. "2022-10-01T11:12:40+02:00").
 *
 * Why this matters: repos evolve their test frameworks over time (e.g., trpc
 * used jest 2020-2023, then vitest). To replay historical commits accurately,
 * we need to use the test setup that was active at that point in time.
 *
 * Invalid-date fallback: If commitDateIso is unparseable or invalid, `new Date()`
 * yields an Invalid Date whose `.getTime()` is NaN. All `commitDate < until`
 * comparisons then evaluate to false (NaN < any number is false), so resolveSetup
 * falls through to the top-level (current) config. This is the SAFE default: the
 * current era's config is the most permissive/correct fallback when the commit
 * date is unknown or malformed.
 *
 * Algorithm:
 * 1. If repo has no priorEras or priorEras is empty, return top-level config.
 * 2. Sort priorEras by `until` ascending (oldest first).
 * 3. For each era, if commitDate < era.until, return that era's config.
 * 4. If no era matches, return top-level config.
 *
 * Does not mutate the input RepoConfig.
 */
export function resolveSetup(repo: RepoConfig, commitDateIso: string): ResolvedSetup {
  if (!repo.priorEras || repo.priorEras.length === 0) {
    return {
      suiteCommand: repo.suiteCommand,
      reportGlob: repo.reportGlob,
      testFileGlob: repo.testFileGlob,
      reportFormat: repo.reportFormat,
      reportBaseDir: undefined,
    };
  }

  const commitDate = new Date(commitDateIso);
  const commitTimestamp = commitDate.getTime();

  const sortedEras = [...repo.priorEras].sort((a, b) => {
    const aTime = new Date(a.until).getTime();
    const bTime = new Date(b.until).getTime();
    return aTime - bTime;
  });

  for (const era of sortedEras) {
    const eraUntilTimestamp = new Date(era.until).getTime();
    if (commitTimestamp < eraUntilTimestamp) {
      return {
        suiteCommand: era.suiteCommand,
        reportGlob: era.reportGlob,
        testFileGlob: era.testFileGlob,
        reportFormat: era.reportFormat,
        reportBaseDir: era.reportBaseDir,
      };
    }
  }

  return {
    suiteCommand: repo.suiteCommand,
    reportGlob: repo.reportGlob,
    testFileGlob: repo.testFileGlob,
    reportFormat: repo.reportFormat,
    reportBaseDir: undefined,
  };
}
