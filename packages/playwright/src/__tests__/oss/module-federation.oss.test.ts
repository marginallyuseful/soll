/**
 * OSS integration scenarios for module-federation/vite — chunk overlay bridging.
 *
 * ┌──────────────────────────────────────────────────────────────────────┐
 * │  WHAT THESE TESTS PROVE                                              │
 * │                                                                      │
 * │  module-federation/vite is a Vite plugin that enables Module        │
 * │  Federation — dynamic chunk loading across application boundaries.  │
 * │  It has Playwright e2e tests in its `tests/` directory and source   │
 * │  code in `src/`.                                                     │
 * │                                                                      │
 * │  This repo exercises chunk overlay in the most challenging context: │
 * │  federated modules create chunks that span application boundaries,  │
 * │  making the source → chunk → test relationship especially important │
 * │  for correct test selection.                                         │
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
import { MODULE_FEDERATION_VITE } from "./pinned-repos.ts";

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
    MODULE_FEDERATION_VITE.name,
    MODULE_FEDERATION_VITE.url,
    MODULE_FEDERATION_VITE.commit,
  );
  allFiles = collectTypeScriptFiles(repoRoot);
  e2eTestFiles = identifyE2eTestFiles(allFiles, repoRoot);
  sourceFiles = identifySourceFiles(allFiles, repoRoot);

  console.log(
    `[module-federation] ${allFiles.length} TS files, ` +
      `${sourceFiles.length} source files, ${e2eTestFiles.length} e2e test files`,
  );
}, 300_000);

// ── SC-BT-01: Graph construction ─────────────────────────────────────────────
//
// Scenario:  Verify soll can parse and build the import graph for
//            the module-federation/vite repo.
//
// Why:       Baseline health check.

describe("module-federation/vite | SC-BT-01 graph construction", () => {
  test("repo has TypeScript files that soll can parse", () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);

    expect(allFiles.length).toBeGreaterThan(0);

    const scope = new Soll({ root: repoRoot, include: [], enable: [] });

    console.log(
      `[SC-BT-01] Files in graph: ${scope.getFiles().length}\n` +
        `          Graph edges: ${scope.graph.edgeCount}\n` +
        `          Parse errors: ${scope.graph.diagnostics.length}`,
    );

    expect(scope.getFiles().length).toBeGreaterThan(0);
  });
});

// ── SC-BT-02: Chunk overlay bridges federated source to e2e test ─────────────
//
// Scenario:  In module federation, chunks cross application boundaries.
//            Source in one "remote" app is bundled into a chunk that a
//            "host" app loads at runtime.  E2e tests test the host app.
//
//            Adding chunk edges bridges: remote source → chunk → host e2e test.
//
// Why:       This is the hardest test selection scenario — the source and test
//            are in completely different module graphs.

describe("module-federation/vite | SC-BT-02 chunk overlay bridging", () => {
  test("source change affects e2e test via chunk overlay", () => {
    if (!ossEnabled() || !buildNativeAvailable()) return;

    if (sourceFiles.length === 0) {
      console.log("[SC-BT-02] No source files found — skipping");
      return;
    }

    const scope = new Soll({ root: repoRoot, include: [], enable: [] });

    const sourceRel = toGitRelative(sourceFiles[0]!, repoRoot);
    const testRel =
      e2eTestFiles.length > 0 ? toGitRelative(e2eTestFiles[0]!, repoRoot) : "tests/basic.spec.ts";

    // Phase 1: Without chunk edges — verify disconnection.
    const before = scope.getAffectedFiles([sourceRel]);
    const beforePaths = new Set(before.affectedFiles.map((f) => f.path));
    const disconnected = !beforePaths.has(testRel);

    console.log(`[SC-BT-02] Phase 1: source=${sourceRel}, test disconnected=${disconnected}`);

    // Phase 2: Add chunk bridge (simulating federated chunk).
    const chunkPath = "dist/remoteEntry.js";
    scope.addNode(chunkPath, { plugin: "bundler", annotations: { type: "chunk" } });
    scope.addEdge(chunkPath, sourceRel, { plugin: "bundler" });
    scope.addEdge(testRel, chunkPath, { plugin: "browser-test" });

    const after = scope.getAffectedFiles([sourceRel]);
    const afterPaths = new Set(after.affectedFiles.map((f) => f.path));

    console.log(
      `[SC-BT-02] Phase 2: test affected=${afterPaths.has(testRel)}\n` +
        `          Total affected: ${after.affectedFiles.length}`,
    );

    expect(afterPaths.has(testRel)).toBe(true);
  });
});

// ── SC-BT-03: Multiple federated remotes → one host test ────────────────────
//
// Scenario:  A host app loads chunks from multiple remote apps.  The e2e test
//            should be affected when ANY remote's source changes.
//
// Why:       Module federation typically involves multiple remotes.  The chunk
//            overlay must handle edges from many remotes to one host test.

describe("module-federation/vite | SC-BT-03 multiple remotes to one host test", () => {
  test("each remote source change triggers the host test", () => {
    if (!ossEnabled() || !buildNativeAvailable()) return;
    if (sourceFiles.length < 2) {
      console.log("[SC-BT-03] Not enough source files — skipping");
      return;
    }

    const scope = new Soll({ root: repoRoot, include: [], enable: [] });

    const testRel =
      e2eTestFiles.length > 0
        ? toGitRelative(e2eTestFiles[0]!, repoRoot)
        : "tests/federation.spec.ts";

    // Remote A: its own entry chunk.
    const remoteA = toGitRelative(sourceFiles[0]!, repoRoot);
    scope.addNode("dist/remoteA-entry.js", { plugin: "bundler", annotations: { type: "chunk" } });
    scope.addEdge("dist/remoteA-entry.js", remoteA, { plugin: "bundler" });
    scope.addEdge(testRel, "dist/remoteA-entry.js", { plugin: "browser-test" });

    // Remote B: its own entry chunk.
    const remoteB = toGitRelative(sourceFiles[1]!, repoRoot);
    scope.addNode("dist/remoteB-entry.js", { plugin: "bundler", annotations: { type: "chunk" } });
    scope.addEdge("dist/remoteB-entry.js", remoteB, { plugin: "bundler" });
    scope.addEdge(testRel, "dist/remoteB-entry.js", { plugin: "browser-test" });

    // Changing either remote should trigger the host test.
    for (const [label, remote] of [
      ["A", remoteA],
      ["B", remoteB],
    ] as const) {
      const affected = scope.getAffectedFiles([remote]);
      const affectedPaths = new Set(affected.affectedFiles.map((f) => f.path));
      console.log(
        `[SC-BT-03] Changed remote${label}: ${remote} — test affected: ${affectedPaths.has(testRel)}`,
      );
      expect(affectedPaths.has(testRel)).toBe(true);
    }
  });
});

// ── SC-BT-04: Non-source change with chunk edges ────────────────────────────
//
// Scenario:  Change a non-source file.  Chunk edges should not cause false
//            positives for the chunk-bridged test.
//
// Why:       Non-source changes must not propagate through chunk overlay edges
//            to trigger e2e tests.
//
// Note:      package.json and README.md may have legitimate importers in some
//            repos (e.g. vite configs that resolve package.json).  The changed
//            file itself and its direct importers are correctly in the affected
//            set — the assertion checks that the chunk-bridged test is NOT.

describe("module-federation/vite | SC-BT-04 non-source change with chunks", () => {
  test("non-source change does not propagate through chunks to e2e test", () => {
    if (!ossEnabled() || !buildNativeAvailable()) return;
    if (sourceFiles.length === 0) return;

    const scope = new Soll({ root: repoRoot, include: [], enable: [] });

    // Set up chunk bridge from a source file to a test.
    const srcRel = toGitRelative(sourceFiles[0]!, repoRoot);
    const testRel = "tests/test.spec.ts";
    scope.addNode("dist/chunk.js", { plugin: "bundler", annotations: { type: "chunk" } });
    scope.addEdge("dist/chunk.js", srcRel, { plugin: "bundler" });
    scope.addEdge(testRel, "dist/chunk.js", { plugin: "browser-test" });

    // Change a non-source file — the bridged test must NOT be reached.
    const affected = scope.getAffectedFiles(["package.json"]);
    const affectedPaths = new Set(affected.affectedFiles.map((f) => f.path));

    console.log(
      `[SC-BT-04] Changed: package.json\n` +
        `          Total affected: ${affected.affectedFiles.length}\n` +
        `          Bridged test affected: ${affectedPaths.has(testRel)}`,
    );

    expect(affectedPaths.has(testRel)).toBe(false);
  });
});
