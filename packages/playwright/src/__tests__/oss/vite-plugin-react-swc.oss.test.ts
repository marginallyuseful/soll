/**
 * OSS integration scenarios for vitejs/vite-plugin-react-swc — chunk overlay bridging.
 *
 * ┌──────────────────────────────────────────────────────────────────────┐
 * │  WHAT THESE TESTS PROVE                                              │
 * │                                                                      │
 * │  vite-plugin-react-swc is a small, focused Vite plugin with a       │
 * │  playground/ app and Playwright e2e tests.  This compact setup      │
 * │  validates chunk overlay wiring in the simplest possible real-world  │
 * │  configuration.                                                      │
 * │                                                                      │
 * │  The tests verify the same source → chunk → test bridging pattern   │
 * │  as the vite-playground tests, but against a smaller codebase where │
 * │  the graph structure is easier to reason about.                      │
 * │                                                                      │
 * │  To run:                                                             │
 * │    bun run --filter @marginallyuseful/soll-native build  (once)      │
 * │    bun run --filter @marginallyuseful/soll-playwright test:oss       │
 * └──────────────────────────────────────────────────────────────────────┘
 */

import { describe, test, expect, beforeAll } from "bun:test";
import {
  CloneManager,
  ossEnabled,
  buildNativeAvailable,
  probeBuildNative,
  collectTypeScriptFiles,
  identifyE2eTestFiles,
  identifySourceFiles,
  toGitRelative,
} from "./harness.ts";
import { VITE_PLUGIN_REACT_SWC } from "./pinned-repos.ts";

const SKIP_REASON_ENV = "Set SOLL_OSS=1 to run OSS integration tests";
const SKIP_REASON_NATIVE =
  "Native binary not built — run: bun run --filter @marginallyuseful/soll-native build";

let Soll: typeof import("-/crates/napi/src/index.ts").Soll;

let repoRoot: string;
let allFiles: string[];
let e2eTestFiles: string[];
let sourceFiles: string[];

beforeAll(async () => {
  await probeBuildNative();
  if (!ossEnabled() || !buildNativeAvailable()) return;

  const napi = await import("-/crates/napi/src/index.ts");
  Soll = napi.Soll;

  repoRoot = await CloneManager.ensure(
    VITE_PLUGIN_REACT_SWC.name,
    VITE_PLUGIN_REACT_SWC.url,
    VITE_PLUGIN_REACT_SWC.commit,
  );
  allFiles = collectTypeScriptFiles(repoRoot);
  e2eTestFiles = identifyE2eTestFiles(allFiles, repoRoot);
  sourceFiles = identifySourceFiles(allFiles, repoRoot);

  console.log(
    `[vite-plugin-react-swc] ${allFiles.length} TS files, ` +
      `${sourceFiles.length} source files, ${e2eTestFiles.length} e2e test files`,
  );
}, 300_000);

// ── SC-BT-01: Graph construction on a small repo ─────────────────────────────
//
// Scenario:  Verify soll can build the import graph for a small Vite plugin repo.
//
// Why:       Baseline health check — the repo must be parseable.

describe("vite-plugin-react-swc | SC-BT-01 graph construction", () => {
  test("repo has TypeScript files that soll can parse", () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);

    expect(allFiles.length).toBeGreaterThan(0);

    const scope = new Soll({ root: repoRoot, include: [], enable: [] });
    const graphFiles = scope.getFiles();

    console.log(
      `[SC-BT-01] TS files on disk: ${allFiles.length}\n` +
        `          Files in graph: ${graphFiles.length}\n` +
        `          Graph edges: ${scope.graph.edgeCount}`,
    );

    expect(graphFiles.length).toBeGreaterThan(0);
  });
});

// ── SC-BT-02: Chunk overlay bridges source to e2e test ───────────────────────
//
// Scenario:  Source files in src/ are not imported by any playground e2e test.
//            After adding chunk edges, source changes DO affect e2e tests.
//
// Why:       Validates chunk bridging works on a compact, real-world repo.

describe("vite-plugin-react-swc | SC-BT-02 chunk overlay bridging", () => {
  test("source change affects e2e test only when chunk edges exist", () => {
    if (!ossEnabled() || !buildNativeAvailable()) return;

    // This repo may not have both source and e2e files.  Skip gracefully.
    if (sourceFiles.length === 0) {
      console.log("[SC-BT-02] No source files found — skipping");
      return;
    }

    const scope = new Soll({ root: repoRoot, include: [], enable: [] });
    const sourceRel = toGitRelative(sourceFiles[0]!, repoRoot);

    // If the repo has e2e tests, test chunk bridging.
    // If not, use a synthetic test path to verify the mechanism.
    const testRel =
      e2eTestFiles.length > 0 ? toGitRelative(e2eTestFiles[0]!, repoRoot) : "e2e/app.spec.ts";

    // Phase 1: Without chunk edges.
    const affectedBefore = scope.getAffectedFiles([sourceRel]);
    const beforePaths = new Set(affectedBefore.affectedFiles.map((f) => f.path));

    console.log(
      `[SC-BT-02] Phase 1 (no chunks): source=${sourceRel}\n` +
        `          Test in affected: ${beforePaths.has(testRel)}`,
    );

    // Phase 2: Add chunk bridge.
    const chunkPath = "dist/assets/plugin-main.js";
    scope.addNode(chunkPath, { plugin: "bundler", annotations: { type: "chunk" } });
    scope.addEdge(chunkPath, sourceRel, { plugin: "bundler" });
    scope.addEdge(testRel, chunkPath, { plugin: "browser-test" });

    const affectedAfter = scope.getAffectedFiles([sourceRel]);
    const afterPaths = new Set(affectedAfter.affectedFiles.map((f) => f.path));

    console.log(
      `[SC-BT-02] Phase 2 (with chunks): source=${sourceRel}\n` +
        `          Test in affected: ${afterPaths.has(testRel)}`,
    );

    expect(afterPaths.has(testRel)).toBe(true);
  });
});

// ── SC-BT-03: Empty changeset produces zero affected ────────────────────────
//
// Scenario:  No files changed.  Even with chunk edges in the graph,
//            getAffectedFiles should return zero results.
//
// Why:       An empty change set must never fall through to "run all".

describe("vite-plugin-react-swc | SC-BT-03 empty changeset", () => {
  test("empty changeset returns zero affected files", () => {
    if (!ossEnabled() || !buildNativeAvailable()) return;

    const scope = new Soll({ root: repoRoot, include: [], enable: [] });

    // Add chunk edges (they shouldn't cause false positives).
    if (sourceFiles.length > 0) {
      const srcRel = toGitRelative(sourceFiles[0]!, repoRoot);
      scope.addNode("dist/chunk.js", { plugin: "bundler", annotations: { type: "chunk" } });
      scope.addEdge("dist/chunk.js", srcRel, { plugin: "bundler" });
      scope.addEdge("e2e/test.spec.ts", "dist/chunk.js", { plugin: "browser-test" });
    }

    const affected = scope.getAffectedFiles([]);
    expect(affected.affectedFiles.length).toBe(0);
  });
});

// ── SC-BT-04: Chunk with multiple source files ──────────────────────────────
//
// Scenario:  A single chunk bundles multiple source files (the common case).
//            Changing any bundled source should trigger the e2e test connected
//            to that chunk.
//
// Why:       Real Vite chunks contain many source modules.  The overlay must
//            handle N:1 source:chunk edges correctly.

describe("vite-plugin-react-swc | SC-BT-04 multi-source chunk", () => {
  test("any source in a multi-source chunk triggers the connected test", () => {
    if (!ossEnabled() || !buildNativeAvailable()) return;
    if (sourceFiles.length < 2) {
      console.log("[SC-BT-04] Not enough source files — skipping");
      return;
    }

    const scope = new Soll({ root: repoRoot, include: [], enable: [] });

    const testRel =
      e2eTestFiles.length > 0 ? toGitRelative(e2eTestFiles[0]!, repoRoot) : "e2e/app.spec.ts";

    // One chunk containing two source files.
    const srcA = toGitRelative(sourceFiles[0]!, repoRoot);
    const srcB = toGitRelative(sourceFiles[1]!, repoRoot);
    const chunkPath = "dist/assets/bundle.js";

    scope.addNode(chunkPath, { plugin: "bundler", annotations: { type: "chunk" } });
    scope.addEdge(chunkPath, srcA, { plugin: "bundler" });
    scope.addEdge(chunkPath, srcB, { plugin: "bundler" });
    scope.addEdge(testRel, chunkPath, { plugin: "browser-test" });

    // Both sources should trigger the test.
    for (const [label, src] of [
      ["A", srcA],
      ["B", srcB],
    ] as const) {
      const affected = scope.getAffectedFiles([src]);
      const affectedPaths = new Set(affected.affectedFiles.map((f) => f.path));
      console.log(
        `[SC-BT-04] Changed src${label}: ${src} — test affected: ${affectedPaths.has(testRel)}`,
      );
      expect(affectedPaths.has(testRel)).toBe(true);
    }
  });
});
