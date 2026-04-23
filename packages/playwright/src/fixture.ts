/**
 * Core fixture logic for soll Playwright integration.
 *
 * Handles test selection (should this test run?) and network recording
 * (which URLs did the test load?). Selection delegates to soll's
 * affected-set computation via NAPI. Recording writes test→chunk edges.
 */

import type { Page, BrowserContext, TestInfo } from "@playwright/test";
import {
  Soll,
  getGitRoot,
  getChangedFiles,
  loadTestChunkEdges,
  appendTestChunkEdge,
} from "-/crates/napi/src/index.ts";
import type { SollInstance, TestChunkEdge } from "-/crates/napi/src/index.ts";
import { isInScope, isHmrUrl, stripOrigin, DEFAULT_HMR_PATTERNS } from "./url-filter.ts";
import type { SollPlaywrightConfig } from "./types.ts";
import * as path from "path";
import * as crypto from "crypto";
import * as fs from "fs";

/** Computes 8-byte content hash of a file. */
function fileContentHash(filePath: string): number[] {
  const content = fs.readFileSync(filePath);
  const hash = crypto.createHash("sha256").update(content).digest();
  return Array.from(hash.subarray(0, 8));
}

/**
 * Core fixture logic: selection check and network recording.
 *
 * This is the implementation behind `sollFixtures`. It handles:
 * 1. Loading test→chunk edges and checking validity
 * 2. Computing affected set via soll
 * 3. Skipping unaffected tests
 * 4. Recording network URLs during test execution
 * 5. Writing updated edges after test completion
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
    // Not in a git repo — run all tests normally.
    await use(page);
    return;
  }

  const changedFiles = getChangedFiles(gitRoot, config.baseBranch);
  const edgeStorePath = path.join(gitRoot, ".soll", "playwright", "edges");
  const overlayPath = path.join(gitRoot, ".soll", "chunk-overlay");

  // Build graph and merge chunk overlay.
  let scope: SollInstance;
  try {
    scope = new Soll({ root: gitRoot, include: [] });
    if (fs.existsSync(overlayPath)) {
      scope.mergeChunkOverlay(overlayPath);
    }
  } catch {
    // Graph build failed — run all tests (fail open).
    await use(page);
    return;
  }

  // Selection: should this test run?
  const testFile = path.relative(gitRoot, testInfo.file).split(path.sep).join("/");
  const testKey = `${testFile}::${testInfo.project.name}`;

  const shouldRun = computeSelection(scope, testKey, testFile, changedFiles, edgeStorePath, config);

  if (!shouldRun) {
    testInfo.skip(true, "soll: not affected");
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

  // Post-test: resolve URLs to chunk nodes and write edges.
  writeEdges(scope, testKey, testFile, gitRoot, recordedUrls, edgeStorePath);
}

/** Determines whether a test should run based on changed files and edge data. */
function computeSelection(
  scope: SollInstance,
  testKey: string,
  testFile: string,
  changedFiles: string[],
  edgeStorePath: string,
  config: SollPlaywrightConfig,
): boolean {
  // Always-run patterns.
  if (config.alwaysRun?.some((p) => new RegExp(p).test(testFile))) return true;

  // Run-all triggers.
  if (config.runAllTriggers?.some((p) => changedFiles.some((f) => new RegExp(p).test(f)))) {
    return true;
  }

  // No changed files = nothing to select against — skip everything.
  if (changedFiles.length === 0) return false;

  // Test file itself changed.
  if (changedFiles.includes(testFile)) return true;

  // Load edges for this test.
  let allEdges: TestChunkEdge[];
  try {
    allEdges = loadTestChunkEdges(edgeStorePath);
  } catch {
    // Edge store missing or corrupt — run all tests.
    return true;
  }
  const testEdges = allEdges.filter((e) => e.testPath === testKey);

  // No edges = new test, always run.
  if (testEdges.length === 0) return true;

  // Compute affected set from soll's graph (includes chunk nodes).
  const affected = scope.getAffectedFiles(changedFiles);
  const affectedPaths = new Set(affected.affectedFiles.map((f) => f.path));

  // Check if any chunk this test loaded is in the affected set.
  for (const edge of testEdges) {
    // Valid edge: chunk is in affected set → test affected.
    if (affectedPaths.has(edge.chunkPath)) return true;

    // Stale edge fallback: check annotation sourceFiles.
    for (const sf of edge.sourceFiles) {
      if (changedFiles.includes(sf)) return true;
    }
  }

  // Static import graph: page objects, fixtures.
  if (affectedPaths.has(testFile)) return true;

  return false;
}

/** Resolves recorded URLs to chunk nodes and writes test→chunk edges. */
function writeEdges(
  scope: SollInstance,
  testKey: string,
  testFile: string,
  gitRoot: string,
  recordedUrls: string[],
  edgeStorePath: string,
): void {
  const testContentHash = fileContentHash(path.join(gitRoot, testFile));
  const uniqueUrls = [...new Set(recordedUrls)];

  // Get all files in the graph to find chunk nodes.
  const allFiles = scope.getFiles();

  for (const url of uniqueUrls) {
    // Try to match the URL path to a chunk node in the graph.
    // URL is like "/assets/checkout-a1b2.js", chunk path is like "dist/assets/checkout-a1b2.js".
    const urlPath = url.startsWith("/") ? url.slice(1) : url;

    const matchingChunk = allFiles.find((f) => f.endsWith(urlPath));

    if (matchingChunk) {
      const chunkFilePath = path.join(gitRoot, matchingChunk);
      let chunkContentHash: number[];
      try {
        chunkContentHash = fileContentHash(chunkFilePath);
      } catch {
        // Chunk file not on disk (dev mode?) — skip this edge.
        continue;
      }

      // Get the source files for this chunk via the graph.
      const chunkAffected = scope.getAffectedFiles([matchingChunk]);
      const sourceFiles = chunkAffected.affectedFiles
        .map((f) => f.path)
        .filter((p) => p !== matchingChunk);

      try {
        appendTestChunkEdge(edgeStorePath, {
          testPath: testKey,
          chunkPath: matchingChunk,
          testContentHash,
          chunkContentHash,
          sourceFiles,
          recordedUrls: [url],
        });
      } catch {
        // Best-effort — don't fail the test over edge persistence.
      }
    }
  }
}
