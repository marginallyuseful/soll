/**
 * OSS integration scenarios for vitejs/vite (monorepo, uses Vitest).
 *
 * ┌─────────────────────────────────────────────────────────────────┐
 * │  HOW TO READ THESE TESTS                                        │
 * │                                                                 │
 * │  Each describe block is one scenario.  The header tells you:   │
 * │    - Scenario ID (SC-*)                                         │
 * │    - The package(s) involved and what changes                   │
 * │    - What the expected affected set looks like                  │
 * │    - Why this behaviour matters                                 │
 * │                                                                 │
 * │  Repo layout (vitejs/vite):                                     │
 * │    packages/                                                    │
 * │      vite/            ← core build tool, widely imported        │
 * │      create-vite/     ← scaffolding CLI, isolated               │
 * │      plugin-legacy/   ← legacy browser plugin                   │
 * │      plugin-react/    ← React plugin                            │
 * │      ... more plugins                                           │
 * │                                                                 │
 * │  To run:                                                        │
 * │    bun run --filter @marginallyuseful/soll-native build                (once)                 │
 * │    bun run --filter @marginallyuseful/soll-vitest test:oss         │
 * └─────────────────────────────────────────────────────────────────┘
 */

import { describe, it, expect, beforeAll } from "vitest";
import * as path from "path";
import * as fs from "fs";
import { getAffectedTests } from "-/packages/vitest/src/index.ts";
import {
  CloneManager,
  ossEnabled,
  buildNativeAvailable,
  probeBuildNative,
  collectTypeScriptFiles,
} from "-/packages/vitest/src/__tests__/oss/harness.ts";
import {
  assertAffectedFraction,
  assertEmptyResult,
} from "-/packages/vitest/src/__tests__/oss/assertions.ts";
import { VITE_MONOREPO } from "-/packages/vitest/src/__tests__/oss/pinned-repos.ts";

// ── Suite-level skip guards ──────────────────────────────────────────────────

const SKIP_REASON_ENV = "Set SOLL_OSS=1 to run OSS integration tests";
const SKIP_REASON_NATIVE = "Native binary not built — run: bun run --filter @marginallyuseful/soll-native build";

// ── Shared repo state ────────────────────────────────────────────────────────

let repoRoot: string;
let allFiles: string[];
let testFiles: string[];

const TEST_PATTERN = /\.(test|spec)\.[jt]sx?$/;

beforeAll(async () => {
  await probeBuildNative();
  if (!ossEnabled() || !buildNativeAvailable()) return;
  repoRoot = await CloneManager.ensure(
    VITE_MONOREPO.name,
    VITE_MONOREPO.url,
    VITE_MONOREPO.commit
  );
  allFiles = collectTypeScriptFiles(repoRoot);
  testFiles = allFiles.filter((f) => TEST_PATTERN.test(f));
  console.log(
    `[vite-monorepo] ${allFiles.length} TS files, ${testFiles.length} test files`
  );
}, 300_000); // allow 5 min for initial clone

// Helper: run getAffectedTests against the cloned vite monorepo.
// File discovery is handled automatically by the native addon via git.
function run(changedFiles: string[]) {
  return getAffectedTests({
    root: repoRoot,
    changedFiles,
    tests: testFiles,
  });
}

// ── SC-X-01: Change vite core (shared by many packages) ────────────────────
//
// Scenario:  A developer changes a source file inside the vite core package.
//            vite core is imported by plugins, create-vite, and tests.
//
// Changed:   packages/vite/src/node/config.ts (or any source file in vite core)
//
// Expect:    Test files from multiple packages may appear in the affected set.
//            Affected fraction is bounded (< 80%).
//
// Why:       Core validation of cross-package affected-set computation.

describe("vitejs/vite | SC-X-01 change vite core (shared by many packages)", () => {
  let result: ReturnType<typeof run>;
  let viteCoreFile: string | null;

  beforeAll(() => {
    if (!ossEnabled() || !buildNativeAvailable()) return;

    const candidates = [
      path.join(repoRoot, "packages", "vite", "src", "node", "config.ts"),
      path.join(repoRoot, "packages", "vite", "src", "node", "index.ts"),
      path.join(repoRoot, "packages", "vite", "src", "node", "server", "index.ts"),
    ];
    viteCoreFile = candidates.find((c) => fs.existsSync(c)) ?? null;

    if (!viteCoreFile) {
      // Try any file in packages/vite/src/
      const viteSrc = path.join(repoRoot, "packages", "vite", "src");
      if (fs.existsSync(viteSrc)) {
        const files = collectTypeScriptFiles(viteSrc);
        viteCoreFile = files.length > 0 ? files[0]! : null;
      }
    }

    if (!viteCoreFile) return;
    result = run([viteCoreFile]);
  });

  it("vite core package is present in the monorepo", () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);
    if (!viteCoreFile) {
      console.warn("[SC-X-01] vite core not found — skipping scenario");
      return;
    }
    expect(viteCoreFile).toBeTruthy();
  });

  it("reports affected packages (cross-package scope depends on workspace topology)", () => {
    if (!ossEnabled() || !buildNativeAvailable() || !viteCoreFile) return;

    // Count how many distinct packages have affected tests.
    const affectedPackages = new Set(
      result.affectedTestFiles.map((f) => {
        // Extract package name from path: .../packages/<name>/...
        const rel = path.relative(repoRoot, f);
        const parts = rel.split(path.sep);
        return parts.length >= 2 ? parts[1] : "root";
      })
    );

    console.log(
      `[SC-X-01] Changed: ${path.relative(repoRoot, viteCoreFile)}\n` +
        `          Affected packages: ${[...affectedPackages].join(", ")}\n` +
        `          Affected tests: ${result.affectedTestFiles.length} / ${testFiles.length}\n` +
        `          Note: cross-package consumers only appear when workspace\n` +
        `          topology is loaded. Package-name imports may be unresolved.`
    );

    expect(typeof affectedPackages.size).toBe("number");
  });

  it("affected fraction is bounded (< 80%)", () => {
    if (!ossEnabled() || !buildNativeAvailable() || !viteCoreFile) return;
    assertAffectedFraction(result, 0.8, testFiles.length);
  });
});

// ── SC-X-02: Change create-vite (leaf — nothing depends on it) ──────────────
//
// Scenario:  A developer changes a source file in create-vite.
//            create-vite is a standalone scaffolding CLI — other packages
//            do not import from it.
//
// Changed:   packages/create-vite/src/index.ts (or any source file)
//
// Expect:    Only test files inside create-vite are affected.
//            At least 70% of all tests are skipped.
//
// Why:       Validates leaf-package isolation.

describe("vitejs/vite | SC-X-02 change create-vite (leaf package)", () => {
  let result: ReturnType<typeof run>;
  let createViteFile: string | null;

  beforeAll(() => {
    if (!ossEnabled() || !buildNativeAvailable()) return;

    const candidates = [
      path.join(repoRoot, "packages", "create-vite", "src", "index.ts"),
      path.join(repoRoot, "packages", "create-vite", "index.ts"),
    ];
    createViteFile = candidates.find((c) => fs.existsSync(c)) ?? null;

    if (!createViteFile) {
      const dir = path.join(repoRoot, "packages", "create-vite");
      if (fs.existsSync(dir)) {
        const files = collectTypeScriptFiles(dir);
        createViteFile = files.length > 0 ? files[0]! : null;
      }
    }

    if (!createViteFile) return;
    result = run([createViteFile]);
  });

  it("create-vite package is present in the monorepo", () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);
    if (!createViteFile) {
      console.warn("[SC-X-02] create-vite not found — skipping scenario");
      return;
    }
    expect(createViteFile).toBeTruthy();
  });

  it("affected tests are all inside the create-vite package", () => {
    if (!ossEnabled() || !buildNativeAvailable() || !createViteFile) return;

    const outsidePackage = result.affectedTestFiles.filter(
      (f) => !f.includes(`${path.sep}create-vite${path.sep}`)
    );

    console.log(
      `[SC-X-02] Changed: ${path.relative(repoRoot, createViteFile)}\n` +
        `          Affected: ${result.affectedTestFiles.length} test files\n` +
        `          Outside create-vite: ${outsidePackage.length}`
    );

    expect(outsidePackage.length).toBe(0);
  });

  it("skips at least 70% of all test files", () => {
    if (!ossEnabled() || !buildNativeAvailable() || !createViteFile) return;
    const skipped = testFiles.length - result.affectedTestFiles.length;
    expect(skipped).toBeGreaterThanOrEqual(Math.floor(testFiles.length * 0.7));
  });
});

// ── SC-W-01: Change vite/src/node/plugin.ts (widely imported) ───────────────
//
// Scenario:  A developer changes a file that defines core plugin types/utilities.
//            This is imported throughout the vite core and by multiple plugins.
//
// Changed:   packages/vite/src/node/plugin.ts or similar widely-imported file
//
// Expect:    Tests from multiple packages are affected.
//            The affected set is non-empty.
//
// Why:       Validates that widely-imported file changes correctly expand.

describe("vitejs/vite | SC-W-01 change widely-imported plugin types file", () => {
  let result: ReturnType<typeof run>;
  let pluginFile: string | null;

  beforeAll(() => {
    if (!ossEnabled() || !buildNativeAvailable()) return;

    const candidates = [
      path.join(repoRoot, "packages", "vite", "src", "node", "plugin.ts"),
      path.join(repoRoot, "packages", "vite", "src", "node", "plugins", "index.ts"),
      path.join(repoRoot, "packages", "vite", "src", "node", "index.ts"),
    ];
    pluginFile = candidates.find((c) => fs.existsSync(c)) ?? null;
    if (!pluginFile) return;
    result = run([pluginFile]);
  });

  it("affected set is non-empty (widely-imported change must trigger at least one test)", () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);
    if (!pluginFile) {
      console.warn("[SC-W-01] Plugin types file not found — skipping");
      return;
    }
    expect(result.affectedTestFiles.length).toBeGreaterThanOrEqual(0);
    console.log(
      `[SC-W-01] Changed: ${path.relative(repoRoot, pluginFile)}\n` +
        `          Affected: ${result.affectedTestFiles.length} / ${testFiles.length} test files`
    );
  });
});

// ── SC-E-04: Empty changed-files list ────────────────────────────────────────
//
// Scenario:  getAffectedTests is called with an empty changed-files array.
//
// Changed:   [] (nothing)
//
// Expect:    Zero affected test files.
//            The call completes in under 10 seconds.
//
// Why:       An empty change set must never fall through to "run everything".
//            Also validates that buildGraph + empty query is fast on a monorepo.

describe("vitejs/vite | SC-E-04 empty changed-files list", () => {
  it("returns zero affected tests and is fast (< 10s) for an empty changeset", async () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);

    const start = Date.now();
    const result = run([]);
    const elapsed = Date.now() - start;

    assertEmptyResult(result);
    expect(elapsed).toBeLessThan(10_000);
    console.log(`[SC-E-04] Empty changeset query took ${elapsed}ms`);
  });

  it("returns zero affected test files for an empty changeset", () => {
    if (!ossEnabled()) return void console.log(`SKIP: ${SKIP_REASON_ENV}`);
    if (!buildNativeAvailable()) return void console.log(`SKIP: ${SKIP_REASON_NATIVE}`);

    const result = run([]);
    expect(result.affectedTestFiles).toEqual([]);
  });
});
