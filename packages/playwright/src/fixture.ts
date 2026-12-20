/**
 * Core fixture logic for soll Playwright integration.
 *
 * Handles test selection (should this test run?) and network recording
 * (which URLs did the test load?). Selection delegates to soll's
 * affected-set computation via NAPI. Recording writes test→chunk edges
 * via the plugin-scoped addEdge/commit API.
 */

import type { Page, BrowserContext, TestInfo } from "@playwright/test";
import { Soll, getGitRoot, getChangedFiles } from "-/crates/napi/src/index.ts";
import type { SollInstance } from "-/crates/napi/src/index.ts";
import {
  isInScope,
  isHmrUrl,
  stripOrigin,
  DEFAULT_HMR_PATTERNS,
} from "-/packages/playwright/src/url-filter.ts";
import type { SollPlaywrightConfig, SelectionReason } from "-/packages/playwright/src/types.ts";
import * as path from "path";

/**
 * Core fixture logic: selection check and network recording.
 *
 * This is the implementation behind `sollFixtures`. It handles:
 * 1. Building the graph with bundler and browser-test provisions enabled
 * 2. Skipping unaffected tests with a reason annotation
 * 3. Recording network URLs during test execution
 * 4. Writing updated test→chunk edges after test completion
 */
export async function sollPageFixture(
  page: Page,
  context: BrowserContext,
  use: (page: Page) => Promise<void>,
  testInfo: TestInfo,
  config: SollPlaywrightConfig,
): Promise<void> {
  let gitRoot: string;
  try {
    gitRoot = getGitRoot();
  } catch {
    testInfo.annotations.push({
      type: "soll",
      description: "not in a git repo, running by default",
    });
    await use(page);
    return;
  }

  const changedFiles = getChangedFiles(gitRoot, config.baseBranch);

  // Build graph with bundler and browser-test provisions enabled.
  // This loads source→chunk edges (bundler) and test→chunk edges (browser-test,
  // from previous runs) so getAffectedFiles naturally traverses through chunks.
  let scope: SollInstance;
  try {
    scope = new Soll({ root: gitRoot, include: [], enable: ["bundler", "browser-test"] });
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    console.warn(`[soll] initialization failed, running all tests: ${msg}`);
    testInfo.annotations.push({
      type: "soll",
      description: "initialization failed, running as fallback",
    });
    await use(page);
    return;
  }

  // Selection: should this test run?
  const testFile = path.relative(gitRoot, testInfo.file).split(path.sep).join("/");
  const result = selectTest(scope, testFile, changedFiles, config);

  testInfo.annotations.push({ type: "soll", description: result.reason });

  if (!result.selected) {
    testInfo.skip(true, `soll: ${result.reason}`);
    await use(page);
    return;
  }

  // Recording: instrument page to collect URLs.
  const inScopeOrigins = new Set(config.inScopeOrigins ?? []);
  const hmrPatterns = config.hmrPatterns ?? DEFAULT_HMR_PATTERNS;
  const recordedUrls: string[] = [];

  const recordResponse = (url: string): void => {
    if (!isInScope(url, inScopeOrigins)) return;
    const urlPath = stripOrigin(url);
    if (isHmrUrl(urlPath, hmrPatterns)) return;
    recordedUrls.push(urlPath);
  };

  page.on("response", (response) => recordResponse(response.url()));
  context.on("page", (newPage) => {
    newPage.on("response", (response) => recordResponse(response.url()));
  });

  await use(page);

  // Post-test: resolve URLs to chunk nodes and persist test→chunk edges.
  const allFiles = scope.getFiles();
  const uniqueUrls = [...new Set(recordedUrls)];

  for (const url of uniqueUrls) {
    let urlPath = url.startsWith("/") ? url.slice(1) : url;
    // Next.js serves .next/ files under /_next/ — translate back to filesystem path.
    if (urlPath.startsWith("_next/")) {
      urlPath = ".next/" + urlPath.slice("_next/".length);
    }
    const matchingChunk = allFiles.find((f) => f.endsWith(urlPath));

    if (matchingChunk) {
      try {
        scope.addEdge(testFile, matchingChunk, { plugin: "browser-test" });
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(`[soll] failed to record edge ${testFile} → ${matchingChunk}: ${msg}`);
      }
    }
  }

  try {
    scope.commit("browser-test");
  } catch (err) {
    const msg = err instanceof Error ? err.message : String(err);
    console.warn(`[soll] failed to commit browser-test edges: ${msg}`);
  }
}

/** Determines whether a test should run based on changed files and the import graph. */
function selectTest(
  scope: SollInstance,
  testFile: string,
  changedFiles: string[],
  config: SollPlaywrightConfig,
): SelectionReason {
  // Always-run patterns.
  const matchedPattern = config.alwaysRun?.find((p) => new RegExp(p).test(testFile));
  if (matchedPattern) {
    return { selected: true, reason: `matches alwaysRun pattern: ${matchedPattern}` };
  }

  // No changed files = nothing to select against — skip everything.
  if (changedFiles.length === 0) {
    return { selected: false, reason: "no changed files detected" };
  }

  // Test file itself changed.
  if (changedFiles.includes(testFile)) {
    return { selected: true, reason: "test file changed directly" };
  }

  // The graph already has test→chunk→source edges from `enable: ['bundler', 'browser-test']`,
  // so BFS naturally finds affected tests.
  const affected = scope.getAffectedFiles(changedFiles, { task: "test" });
  const affectedPaths = new Set(affected.affectedFiles.map((f) => f.path));

  if (affectedPaths.has(testFile)) {
    return { selected: true, reason: "affected via import graph" };
  }

  return { selected: false, reason: "not in affected set" };
}
