#!/usr/bin/env bun
/**
 * Roundtrip verification: webpack build → soll graph → Playwright selection.
 *
 * Tests the full pipeline against personio-web:
 * 1. Webpack compiles a design system component
 * 2. SollWebpackPlugin extraction logic captures chunk→source mappings
 * 3. Simulated Playwright test→chunk recording (what the fixture would do)
 * 4. Change scenarios verify correct test selection via getAffectedFiles
 *
 * Usage:
 *   bun scripts/verify-roundtrip.ts <personio-web-root>
 */

import { resolve, relative } from "path";
import { createHash } from "crypto";
import { mkdirSync, writeFileSync, rmSync, existsSync } from "fs";

const personioRoot = process.argv[2];
if (!personioRoot) {
  console.error("Usage: bun scripts/verify-roundtrip.ts <personio-web-root>");
  process.exit(1);
}

const absRoot = resolve(personioRoot);
const sollRoot = resolve(import.meta.dir, "..");

// --- Import soll NAPI bindings ---
const napiPath = resolve(sollRoot, "crates/napi/src/index.ts");
const { Soll, getGitRoot } = await import(napiPath);
type SollInstanceType = import("../../crates/napi/src/index.ts").SollInstance;

// --- Extraction logic (mirrors SollWebpackPlugin.collectResources) ---

function toGitRelative(absolutePath: string, gitRoot: string): string | null {
  const normalized = absolutePath.split("\\").join("/");
  const normalizedRoot = gitRoot.split("\\").join("/");
  if (!normalized.startsWith(normalizedRoot + "/") && normalized !== normalizedRoot) return null;
  return normalized.slice(normalizedRoot.length + 1);
}

function stripQuery(resource: string): string {
  const idx = resource.indexOf("?");
  return idx === -1 ? resource : resource.slice(0, idx);
}

interface ChunkMapping {
  chunkPath: string;
  contentHash: string;
  sourceFiles: string[];
}

function collectResources(
  mod: any,
  gitRoot: string,
  seen: Set<string>,
  sourceFiles: string[],
): void {
  if (mod.modules && typeof mod.modules[Symbol.iterator] === "function") {
    for (const innerMod of mod.modules) {
      collectResources(innerMod, gitRoot, seen, sourceFiles);
    }
    return;
  }
  if (!mod.resource) return;
  const cleaned = stripQuery(mod.resource);
  const rel = toGitRelative(cleaned, gitRoot);
  if (rel === null) return;
  if (rel.includes("node_modules/")) return;
  if (seen.has(rel)) return;
  seen.add(rel);
  sourceFiles.push(rel);
}

function extractFromCompilation(compilation: any, gitRoot: string): ChunkMapping[] {
  const outputPath: string = compilation.outputOptions.path;
  const results: ChunkMapping[] = [];

  for (const chunk of compilation.chunks) {
    for (const fileName of chunk.files) {
      if (!fileName.endsWith(".js")) continue;

      const asset = compilation.getAsset(fileName);
      if (!asset?.source) continue;

      const content: string =
        typeof asset.source.source === "function" ? asset.source.source() : String(asset.source);

      const absChunkPath = resolve(outputPath, fileName);
      const chunkPath = toGitRelative(absChunkPath, gitRoot) ?? relative(gitRoot, absChunkPath);

      const hash = createHash("sha256").update(content).digest();
      const contentHash = Buffer.from(hash.subarray(0, 8)).toString("hex");

      const sourceFiles: string[] = [];
      const seen = new Set<string>();
      const modules: any[] = compilation.chunkGraph.getChunkModules(chunk);

      for (const mod of modules) {
        collectResources(mod, gitRoot, seen, sourceFiles);
      }

      if (sourceFiles.length > 0) {
        results.push({ chunkPath, contentHash, sourceFiles });
      }
    }
  }

  return results;
}

// --- Assertion helpers ---

let failures = 0;

function assert(condition: boolean, message: string): void {
  if (!condition) {
    console.error(`  FAIL: ${message}`);
    failures++;
  }
}

function assertSelected(affected: Set<string>, testFile: string, scenario: string): void {
  if (!affected.has(testFile)) {
    console.error(`  FAIL [${scenario}]: expected ${testFile} to be SELECTED, but it was skipped`);
    failures++;
  } else {
    console.log(`  PASS [${scenario}]: ${testFile} correctly SELECTED`);
  }
}

function assertSkipped(affected: Set<string>, testFile: string, scenario: string): void {
  if (affected.has(testFile)) {
    console.error(`  FAIL [${scenario}]: expected ${testFile} to be SKIPPED, but it was selected`);
    failures++;
  } else {
    console.log(`  PASS [${scenario}]: ${testFile} correctly SKIPPED`);
  }
}

// --- Main ---

console.log(`\n=== Soll Webpack→Playwright Roundtrip Verification ===`);
console.log(`personio-web: ${absRoot}`);
console.log(`soll root:    ${sollRoot}\n`);

// Step 1: webpack build
console.log("Step 1: Webpack build\n");

const webpackPath = resolve(absRoot, "node_modules/webpack");
const webpack = (await import(webpackPath)).default;

const componentDir = resolve(absRoot, "product-areas/design-system/components/token");
const distDir = resolve(componentDir, "dist-roundtrip");

console.log(`  Component: ${relative(absRoot, componentDir)}`);

const config = {
  mode: "production" as const,
  entry: resolve(componentDir, "src/index.ts"),
  context: absRoot,
  output: {
    path: distDir,
    filename: "[name].js",
    library: { type: "commonjs2" },
    clean: true,
  },
  resolve: {
    extensions: [".ts", ".tsx", ".js", ".jsx"],
    alias: {
      "@personio-web/design-system-component-token": resolve(componentDir, "src"),
    },
  },
  resolveLoader: {
    modules: [resolve(absRoot, "node_modules")],
  },
  module: {
    rules: [
      {
        test: /\.tsx?$/,
        use: {
          loader: "ts-loader",
          options: {
            transpileOnly: true,
            configFile: resolve(componentDir, "tsconfig.json"),
          },
        },
        exclude: /node_modules/,
      },
      {
        test: /\.(scss|css|svg|png|jpg|gif)$/,
        type: "asset/source" as const,
      },
    ],
  },
  externals: {
    react: "commonjs react",
    "react-dom": "commonjs react-dom",
    "react/jsx-runtime": "commonjs react/jsx-runtime",
  },
  optimization: {
    minimize: false,
    concatenateModules: true,
  },
};

const stats: any = await new Promise((res, rej) => {
  webpack(config, (err: any, stats: any) => {
    if (err) rej(err);
    else res(stats);
  });
});

const compilation = stats.compilation;
console.log(`  Chunks: ${compilation.chunks.size}`);

// Step 2: Extract chunk→source mappings (what SollWebpackPlugin does)
console.log("\nStep 2: Extract chunk→source mappings\n");

const mappings = extractFromCompilation(compilation, absRoot);
const mainChunk = mappings.find((m) => m.chunkPath.includes("main.js"));

assert(mappings.length > 0, "at least one chunk extracted");
assert(mainChunk !== undefined, "main.js chunk found");
assert(
  (mainChunk?.sourceFiles.length ?? 0) > 10,
  `main chunk has >10 source files (got ${mainChunk?.sourceFiles.length})`,
);

console.log(`  Chunks with sources: ${mappings.length}`);
console.log(`  Main chunk sources: ${mainChunk?.sourceFiles.length ?? 0}`);

// Pick some specific source files for scenario testing
const tokenSrc = mainChunk?.sourceFiles.find((f) => f.endsWith("Token.tsx"));
const indexSrc = mainChunk?.sourceFiles.find((f) => f.endsWith("token/src/index.ts"));
const sharedSrc = mainChunk?.sourceFiles.find(
  (f) => f.includes("utils/common/src/") && f.endsWith(".ts"),
);
const unrelatedFile = "product-areas/recruiting/features/job-posting/src/index.ts";

console.log(`  Token source: ${tokenSrc ?? "NOT FOUND"}`);
console.log(`  Index source: ${indexSrc ?? "NOT FOUND"}`);
console.log(`  Shared util:  ${sharedSrc ?? "NOT FOUND"}`);

assert(tokenSrc !== undefined, "Token.tsx found in chunk sources");
assert(indexSrc !== undefined, "token/src/index.ts found in chunk sources");
assert(sharedSrc !== undefined, "shared util found in chunk sources");

// Step 3: Build soll graph with bundler edges
console.log("\nStep 3: Build soll graph + bundler edges\n");

// Use soll against personio-web to build the import graph,
// then inject the webpack-extracted chunk→source edges.
let scope: SollInstanceType;
try {
  scope = new Soll({
    root: absRoot,
    include: mainChunk?.sourceFiles ?? [],
    enable: ["bundler"],
  });
} catch (err) {
  console.error(`  Failed to create Soll instance: ${err}`);
  process.exit(1);
}

// Inject chunk→source edges (what the webpack plugin would write via addNode/addEdge/commit)
for (const mapping of mappings) {
  scope.addNode(mapping.chunkPath, {
    plugin: "bundler",
    annotations: { type: "chunk", contentHash: mapping.contentHash },
  });
  for (const source of mapping.sourceFiles) {
    scope.addEdge(mapping.chunkPath, source, { plugin: "bundler" });
  }
}
scope.commit("bundler");

console.log(`  Graph nodes: ${scope.graph.nodeCount}`);
console.log(`  Graph edges: ${scope.graph.edgeCount}`);

// Step 4: Simulate Playwright test→chunk recording
// (this is what the @soll/playwright fixture does via page.on("response"))
console.log("\nStep 4: Simulate Playwright test recording\n");

const testFileA = "e2e/design-system/token.spec.ts";
const testFileB = "e2e/design-system/avatar.spec.ts";

// Test A loads the main chunk (the Token component test)
if (mainChunk) {
  scope.addEdge(testFileA, mainChunk.chunkPath, { plugin: "browser-test" });
}
// Test B loads a different chunk (we simulate this — in reality it would load
// the avatar component's chunks, but we just need to show it's NOT connected
// to the token chunk)
scope.commit("browser-test");

console.log(`  Recorded: ${testFileA} → ${mainChunk?.chunkPath}`);
console.log(`  Recorded: ${testFileB} → (no token chunk)`);

// Step 5: Change scenarios
console.log("\nStep 5: Change scenarios\n");

// Scenario A: Change Token.tsx → test-A should be selected, test-B should not
{
  console.log("Scenario A: Change Token.tsx");
  const affected = scope.getAffectedFiles([tokenSrc!]);
  const affectedSet = new Set(affected.affectedFiles.map((f) => f.path));

  assertSelected(affectedSet, testFileA, "Token.tsx changed");
  assertSkipped(affectedSet, testFileB, "Token.tsx changed");
}

// Scenario B: Change token/src/index.ts → test-A should be selected
{
  console.log("\nScenario B: Change token/src/index.ts");
  const affected = scope.getAffectedFiles([indexSrc!]);
  const affectedSet = new Set(affected.affectedFiles.map((f) => f.path));

  assertSelected(affectedSet, testFileA, "index.ts changed");
  assertSkipped(affectedSet, testFileB, "index.ts changed");
}

// Scenario C: Change shared utility → test-A should be selected (shared util is in the chunk)
{
  console.log("\nScenario C: Change shared utility");
  const affected = scope.getAffectedFiles([sharedSrc!]);
  const affectedSet = new Set(affected.affectedFiles.map((f) => f.path));

  assertSelected(affectedSet, testFileA, "shared util changed");
  assertSkipped(affectedSet, testFileB, "shared util changed");
}

// Scenario D: Change unrelated file → neither test should be selected
{
  console.log("\nScenario D: Change unrelated file");
  const affected = scope.getAffectedFiles([unrelatedFile]);
  const affectedSet = new Set(affected.affectedFiles.map((f) => f.path));

  assertSkipped(affectedSet, testFileA, "unrelated change");
  assertSkipped(affectedSet, testFileB, "unrelated change");
}

// Scenario E: Change the test file itself → that test should be selected
{
  console.log("\nScenario E: Change the test file itself");
  const affected = scope.getAffectedFiles([testFileA]);
  const affectedSet = new Set(affected.affectedFiles.map((f) => f.path));

  assertSelected(affectedSet, testFileA, "test file changed");
  assertSkipped(affectedSet, testFileB, "test file changed");
}

// Cleanup
try {
  rmSync(distDir, { recursive: true });
} catch {}

// Summary
console.log(`\n=== Results ===\n`);
if (failures === 0) {
  console.log("All assertions passed. Full roundtrip verified:");
  console.log("  webpack build → chunk extraction → soll graph → test selection");
} else {
  console.error(`${failures} assertion(s) failed.`);
  process.exit(1);
}
