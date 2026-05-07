/**
 * @soll/playwright — Playwright integration for soll.
 *
 * Scopes E2E test runs to only the tests affected by changed files,
 * using soll's import graph augmented with bundler chunk→source mappings.
 *
 * Two ways to use:
 *
 * 1. **Fixture mixin** (recommended) — compose into your existing fixtures:
 *    ```ts
 *    import { sollFixtures } from "@marginallyuseful/soll-playwright";
 *    export const test = base.extend(sollFixtures);
 *    ```
 *
 * 2. **Pre-composed test** — for projects with no custom fixtures:
 *    ```ts
 *    import { test, expect } from "@marginallyuseful/soll-playwright";
 *    ```
 */

import type { TestType, PlaywrightTestArgs, PlaywrightTestOptions } from "@playwright/test";
import { test as base, expect } from "@playwright/test";
import { sollPageFixture } from "-/packages/playwright/src/fixture.ts";
import type { SollPlaywrightConfig } from "-/packages/playwright/src/types.ts";

export type { SollPlaywrightConfig, SelectionReason } from "-/packages/playwright/src/types.ts";
export { expect };

/** Fixture types added by the soll Playwright integration. */
interface SollFixtures {
  sollConfig: SollPlaywrightConfig;
}

/**
 * Fixture mixin for existing Playwright fixture chains.
 *
 * Compose into your test fixtures to enable soll-based test selection:
 * ```typescript
 * import { sollFixtures } from "@marginallyuseful/soll-playwright";
 * import { test as base } from "@playwright/test";
 * export const test = base.extend(sollFixtures);
 * ```
 */
export const sollFixtures: Parameters<typeof base.extend<SollFixtures>>[0] = {
  sollConfig: [{} as SollPlaywrightConfig, { option: true }],
  page: async ({ page, context, sollConfig }, use, testInfo) => {
    await sollPageFixture(page, context, use, testInfo, sollConfig);
  },
};

/** Pre-composed test with soll fixture for zero-fixture users. */
export const test: TestType<PlaywrightTestArgs & PlaywrightTestOptions & SollFixtures, {}> =
  base.extend<SollFixtures>(sollFixtures);
