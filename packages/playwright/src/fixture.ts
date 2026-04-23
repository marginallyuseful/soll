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
import { isInScope, isHmrUrl, stripOrigin, DEFAULT_HMR_PATTERNS } from "./url-filter.ts";
import type { SollPlaywrightConfig, SelectionReason } from "./types.ts";
import * as path from "path";

/** Input for test selection — groups related args into a single object. */
export interface SelectionInput {
  /** The soll graph instance with overlays and edges loaded. */
  scope: SollInstance;
  /** Git-root-relative path to the test file. */
  testFile: string;
  /** List of git-root-relative changed file paths. */
  changedFiles: string[];
  /** Fixture configuration. */
  config: SollPlaywrightConfig;
}

/**
 * Determines whether a test should run based on changed files and the import graph.
 *
 * With `enable: ['bundler', 'browser-test']`, the graph already contains
 * source→chunk edges (from bundler) and test→chunk edges (from browser-test,
 * persisted from previous runs). So `getAffectedFiles(changedFiles)` naturally
 * includes test files that loaded affected chunks. Selection is just "is testFile
 * in the affected set?". Exported for testing.
 */
export function computeSelection(input: SelectionInput): SelectionReason {
  const { scope, testFile, changedFiles, config } = input;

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

  // Compute affected set — the graph already has test→chunk→source edges
  // from `enable: ['bundler', 'browser-test']`, so BFS naturally finds affected tests.
  const affected = scope.getAffectedFiles(changedFiles);
  const affectedPaths = new Set(affected.affectedFiles.map((f) => f.path));

  if (affectedPaths.has(testFile)) {
    return { selected: true, reason: "affected via import graph" };
  }

  return { selected: false, reason: "not in affected set" };
}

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
  // `enable: ['bundler', 'browser-test']` loads source→chunk edges (bundler)
  // and test→chunk edges (browser-test, from previous runs) so that
  // getAffectedFiles naturally traverses through chunks to find affected tests.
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

  const result = computeSelection({ scope, testFile, changedFiles, config });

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

  // Post-test: resolve URLs to chunk nodes and write edges via plugin-scoped API.
  writeEdges(scope, testFile, recordedUrls);
}

/**
 * Resolves recorded URLs to chunk nodes and writes test→chunk edges.
 *
 * Uses the plugin-scoped `addEdge` / `commit` API so edges are persisted
 * to `.soll/browser-test` and merged on the next run.
 */
function writeEdges(scope: SollInstance, testFile: string, recordedUrls: string[]): void {
  const allFiles = scope.getFiles();
  const uniqueUrls = [...new Set(recordedUrls)];

  for (const url of uniqueUrls) {
    const urlPath = url.startsWith("/") ? url.slice(1) : url;
    const matchingChunk = allFiles.find((f) => f.endsWith(urlPath));

    if (matchingChunk) {
      try {
        scope.addEdge(testFile, matchingChunk, { plugin: "browser-test" });
      } catch {
        // Best-effort — don't fail the test over edge persistence.
      }
    }
  }

  try {
    scope.commit("browser-test");
  } catch {
    // Best-effort — don't fail the test over edge persistence.
  }
}
