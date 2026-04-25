#!/usr/bin/env bun
/**
 * Roundtrip verification: webpack build → soll graph → Playwright selection.
 *
 * Tests the full pipeline against personio-web in two modes:
 *
 * Part 1 (library build):
 *   Webpack compiles a design system component as a library.
 *   Verifies chunk→source extraction and basic change scenarios.
 *
 * Part 2 (Module Federation build):
 *   Webpack compiles the same component with ModuleFederationPlugin.
 *   Verifies parent→child chunk edges enable selection through
 *   __remote/entry.js → child chunk → source file.
 *
 * Usage:
 *   bun scripts/verify-roundtrip.ts <personio-web-root>
 */

import { resolve, relative } from "path";
import { createHash } from "crypto";
import { rmSync } from "fs";

const personioRoot = process.argv[2];
if (!personioRoot) {
  console.error("Usage: bun scripts/verify-roundtrip.ts <personio-web-root>");
  process.exit(1);
}

const absRoot = resolve(personioRoot);
const sollRoot = resolve(import.meta.dir, "..");

// --- Import soll NAPI bindings ---
const napiPath = resolve(sollRoot, "crates/napi/src/index.ts");
const { Soll } = await import(napiPath);
type SollInstanceType = import("../../crates/napi/src/index.ts").SollInstance;

// --- Import webpack from personio-web ---
const webpack = (await import(resolve(absRoot, "node_modules/webpack"))).default;

// --- Extraction helpers (mirrors SollWebpackPlugin) ---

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

interface ChunkRelation {
  parentPath: string;
  childPath: string;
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

      results.push({ chunkPath, contentHash, sourceFiles });
    }
  }

  return results;
}

/** Extracts parent→child chunk relationships from webpack stats (for Module Federation). */
function extractChunkRelationships(compilation: any, gitRoot: string): ChunkRelation[] {
  const outputPath: string = compilation.outputOptions.path;
  const statsJson = compilation.getStats().toJson({
    chunks: true,
    chunkRelations: true,
    chunkModules: false,
    modules: false,
    assets: false,
  });

  const chunkIdToPath = new Map<number | string, string>();
  for (const chunk of statsJson.chunks ?? []) {
    const jsFile = chunk.files?.find((f: string) => f.endsWith(".js"));
    if (!jsFile) continue;
    const absPath = resolve(outputPath, jsFile);
    const relPath = toGitRelative(absPath, gitRoot);
    if (relPath) {
      chunkIdToPath.set(chunk.id, relPath);
    }
  }

  const relations: ChunkRelation[] = [];
  for (const chunk of statsJson.chunks ?? []) {
    const parentPath = chunkIdToPath.get(chunk.id);
    if (!parentPath) continue;
    for (const childId of chunk.children ?? []) {
      const childPath = chunkIdToPath.get(childId);
      if (childPath) {
        relations.push({ parentPath, childPath });
      }
    }
  }

  return relations;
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

/** Runs a webpack build and returns the stats object. */
async function build(config: any): Promise<any> {
  return new Promise((res, rej) => {
    webpack(config, (err: any, stats: any) => {
      if (err) rej(err);
      else res(stats);
    });
  });
}

// --- Shared webpack config pieces ---

const componentDir = resolve(absRoot, "product-areas/design-system/components/token");

const sharedRules = [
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
];

const sharedExternals = {
  react: "commonjs react",
  "react-dom": "commonjs react-dom",
  "react/jsx-runtime": "commonjs react/jsx-runtime",
};

// =====================================================================
// Part 1: Library build (no federation)
// =====================================================================

console.log(`\n=== Soll Webpack→Playwright Roundtrip Verification ===`);
console.log(`personio-web: ${absRoot}`);
console.log(`soll root:    ${sollRoot}\n`);

console.log("══════════════════════════════════════════════");
console.log("Part 1: Library build (no federation)");
console.log("══════════════════════════════════════════════\n");

const distLibrary = resolve(componentDir, "dist-roundtrip-lib");

console.log("Step 1.1: Webpack library build\n");
console.log(`  Component: ${relative(absRoot, componentDir)}`);

const libraryStats = await build({
  mode: "production" as const,
  entry: resolve(componentDir, "src/index.ts"),
  context: absRoot,
  output: {
    path: distLibrary,
    filename: "[name].js",
    library: { type: "commonjs2" },
    clean: true,
  },
  resolve: { extensions: [".ts", ".tsx", ".js", ".jsx"] },
  resolveLoader: { modules: [resolve(absRoot, "node_modules")] },
  module: { rules: sharedRules },
  externals: sharedExternals,
  optimization: { minimize: false, concatenateModules: true },
});

const libCompilation = libraryStats.compilation;
console.log(`  Chunks: ${libCompilation.chunks.size}`);

console.log("\nStep 1.2: Extract chunk→source mappings\n");

const libMappings = extractFromCompilation(libCompilation, absRoot);
const libMainChunk = libMappings.find((m) => m.chunkPath.includes("main.js"));

assert(libMappings.length > 0, "at least one chunk extracted");
assert(libMainChunk !== undefined, "main.js chunk found");
assert(
  (libMainChunk?.sourceFiles.length ?? 0) > 10,
  `main chunk has >10 source files (got ${libMainChunk?.sourceFiles.length})`,
);

console.log(`  Chunks with sources: ${libMappings.length}`);
console.log(`  Main chunk sources: ${libMainChunk?.sourceFiles.length ?? 0}`);

const tokenSrc = libMainChunk?.sourceFiles.find((f) => f.endsWith("Token.tsx"));
const indexSrc = libMainChunk?.sourceFiles.find((f) => f.endsWith("token/src/index.ts"));
const sharedSrc = libMainChunk?.sourceFiles.find(
  (f) => f.includes("utils/common/src/") && f.endsWith(".ts"),
);
const unrelatedFile = "product-areas/recruiting/features/job-posting/src/index.ts";

assert(tokenSrc !== undefined, "Token.tsx found in chunk sources");
assert(indexSrc !== undefined, "token/src/index.ts found in chunk sources");
assert(sharedSrc !== undefined, "shared util found in chunk sources");

console.log("\nStep 1.3: Build soll graph + bundler edges\n");

let scope: SollInstanceType = new Soll({
  root: absRoot,
  include: libMainChunk?.sourceFiles ?? [],
  enable: ["bundler"],
});

for (const mapping of libMappings) {
  if (mapping.sourceFiles.length === 0) continue;
  scope.addNode(mapping.chunkPath, {
    plugin: "bundler",
    annotations: { type: "chunk", contentHash: mapping.contentHash },
  });
  for (const source of mapping.sourceFiles) {
    scope.addEdge(mapping.chunkPath, source, { plugin: "bundler" });
  }
}
scope.commit("bundler");

console.log(`  Graph edges: ${scope.graph.edgeCount}`);

console.log("\nStep 1.4: Simulate Playwright test recording\n");

const testFileA = "e2e/design-system/token.spec.ts";
const testFileB = "e2e/design-system/avatar.spec.ts";

if (libMainChunk) {
  scope.addEdge(testFileA, libMainChunk.chunkPath, { plugin: "browser-test" });
}
scope.commit("browser-test");

console.log(`  Recorded: ${testFileA} → ${libMainChunk?.chunkPath}`);
console.log(`  Recorded: ${testFileB} → (no token chunk)`);

console.log("\nStep 1.5: Change scenarios\n");

{
  console.log("Scenario A: Change Token.tsx");
  const affected = scope.getAffectedFiles([tokenSrc!]);
  const s = new Set(affected.affectedFiles.map((f: any) => f.path));
  assertSelected(s, testFileA, "Token.tsx changed");
  assertSkipped(s, testFileB, "Token.tsx changed");
}
{
  console.log("\nScenario B: Change token/src/index.ts");
  const affected = scope.getAffectedFiles([indexSrc!]);
  const s = new Set(affected.affectedFiles.map((f: any) => f.path));
  assertSelected(s, testFileA, "index.ts changed");
  assertSkipped(s, testFileB, "index.ts changed");
}
{
  console.log("\nScenario C: Change shared utility");
  const affected = scope.getAffectedFiles([sharedSrc!]);
  const s = new Set(affected.affectedFiles.map((f: any) => f.path));
  assertSelected(s, testFileA, "shared util changed");
  assertSkipped(s, testFileB, "shared util changed");
}
{
  console.log("\nScenario D: Change unrelated file");
  const affected = scope.getAffectedFiles([unrelatedFile]);
  const s = new Set(affected.affectedFiles.map((f: any) => f.path));
  assertSkipped(s, testFileA, "unrelated change");
  assertSkipped(s, testFileB, "unrelated change");
}
{
  console.log("\nScenario E: Change the test file itself");
  const affected = scope.getAffectedFiles([testFileA]);
  const s = new Set(affected.affectedFiles.map((f: any) => f.path));
  assertSelected(s, testFileA, "test file changed");
  assertSkipped(s, testFileB, "test file changed");
}

try {
  rmSync(distLibrary, { recursive: true });
} catch {}

// =====================================================================
// Part 2: Module Federation build
// =====================================================================

console.log("\n══════════════════════════════════════════════");
console.log("Part 2: Module Federation build");
console.log("══════════════════════════════════════════════\n");

const distFederation = resolve(componentDir, "dist-roundtrip-fed");

console.log("Step 2.1: Webpack federation build\n");

const fedStats = await build({
  mode: "production" as const,
  entry: {},
  context: absRoot,
  output: {
    path: distFederation,
    filename: "[name].js",
    clean: true,
    publicPath: "auto",
  },
  resolve: { extensions: [".ts", ".tsx", ".js", ".jsx"] },
  resolveLoader: { modules: [resolve(absRoot, "node_modules")] },
  module: { rules: sharedRules },
  externals: sharedExternals,
  optimization: { minimize: false, concatenateModules: false },
  plugins: [
    new webpack.container.ModuleFederationPlugin({
      name: "designSystemToken",
      filename: "__remote/entry.js",
      exposes: {
        "./Token": resolve(componentDir, "src/index.ts"),
      },
      shared: {
        react: { singleton: true, eager: false },
        "react-dom": { singleton: true, eager: false },
      },
    }),
  ],
});

const fedCompilation = fedStats.compilation;
console.log(`  Chunks: ${fedCompilation.chunks.size}`);

console.log("\nStep 2.2: Extract chunk→source mappings + chunk relationships\n");

const fedMappings = extractFromCompilation(fedCompilation, absRoot);
const fedRelations = extractChunkRelationships(fedCompilation, absRoot);

const remoteEntry = fedMappings.find((m) => m.chunkPath.includes("__remote/entry.js"));
const childChunks = fedMappings.filter(
  (m) => !m.chunkPath.includes("entry") && m.sourceFiles.length > 0,
);

console.log(`  Chunks total: ${fedMappings.length}`);
console.log(`  Remote entry: ${remoteEntry?.chunkPath ?? "NOT FOUND"}`);
console.log(`  Child chunks with sources: ${childChunks.length}`);
console.log(`  Chunk parent→child relationships: ${fedRelations.length}`);

for (const rel of fedRelations) {
  console.log(`    ${rel.parentPath} → ${rel.childPath}`);
}

// Find the child chunk containing Token.tsx
const fedTokenChunk = childChunks.find((c) => c.sourceFiles.some((f) => f.endsWith("Token.tsx")));
const fedTokenSrc = fedTokenChunk?.sourceFiles.find((f) => f.endsWith("Token.tsx"));
const fedSharedSrc = fedTokenChunk?.sourceFiles.find(
  (f) => f.includes("utils/common/src/") && f.endsWith(".ts"),
);

assert(remoteEntry !== undefined, "remote entry chunk found");
assert(fedTokenChunk !== undefined, "child chunk with Token.tsx found");
assert(fedRelations.length > 0, "chunk parent→child relationships found");
assert(
  fedRelations.some(
    (r) => r.parentPath === remoteEntry?.chunkPath && r.childPath === fedTokenChunk?.chunkPath,
  ),
  "remote entry → child chunk relationship exists",
);

console.log(
  `\n  Token chunk: ${fedTokenChunk?.chunkPath} (${fedTokenChunk?.sourceFiles.length} sources)`,
);
console.log(`  Token source: ${fedTokenSrc}`);
console.log(`  Shared util: ${fedSharedSrc}`);

console.log("\nStep 2.3: Build soll graph with federation edges\n");

const fedScope: SollInstanceType = new Soll({
  root: absRoot,
  include: fedMappings.flatMap((m) => m.sourceFiles),
  enable: ["bundler"],
});

// Inject chunk→source edges
for (const mapping of fedMappings) {
  if (mapping.sourceFiles.length === 0) continue;
  fedScope.addNode(mapping.chunkPath, {
    plugin: "bundler",
    annotations: { type: "chunk", contentHash: mapping.contentHash },
  });
  for (const source of mapping.sourceFiles) {
    fedScope.addEdge(mapping.chunkPath, source, { plugin: "bundler" });
  }
}

// Inject parent→child chunk edges (the federation piece)
for (const rel of fedRelations) {
  fedScope.addEdge(rel.parentPath, rel.childPath, { plugin: "bundler" });
}

fedScope.commit("bundler");

console.log(`  Graph edges: ${fedScope.graph.edgeCount}`);

console.log("\nStep 2.4: Simulate Playwright test loading remote entry\n");

const fedTestFile = "e2e/design-system/token-federated.spec.ts";
const fedUnrelatedTest = "e2e/recruiting/job-posting.spec.ts";

// The Playwright test loads __remote/entry.js (not the child chunks directly).
// The parent→child edges should allow selection to traverse through.
fedScope.addEdge(fedTestFile, remoteEntry!.chunkPath, { plugin: "browser-test" });
fedScope.commit("browser-test");

console.log(`  Recorded: ${fedTestFile} → ${remoteEntry!.chunkPath}`);
console.log(`  (test only loads remote entry, NOT child chunks directly)`);

console.log("\nStep 2.5: Federation change scenarios\n");

{
  console.log("Scenario F: Change Token.tsx (test loads only __remote/entry.js)");
  const affected = fedScope.getAffectedFiles([fedTokenSrc!]);
  const s = new Set(affected.affectedFiles.map((f: any) => f.path));
  assertSelected(s, fedTestFile, "Token.tsx via federation");
  assertSkipped(s, fedUnrelatedTest, "Token.tsx via federation");
}
{
  console.log("\nScenario G: Change shared utility (traverses federation boundary)");
  const affected = fedScope.getAffectedFiles([fedSharedSrc!]);
  const s = new Set(affected.affectedFiles.map((f: any) => f.path));
  assertSelected(s, fedTestFile, "shared util via federation");
  assertSkipped(s, fedUnrelatedTest, "shared util via federation");
}
{
  console.log("\nScenario H: Change unrelated file (federation should not over-select)");
  const affected = fedScope.getAffectedFiles([unrelatedFile]);
  const s = new Set(affected.affectedFiles.map((f: any) => f.path));
  assertSkipped(s, fedTestFile, "unrelated change (federation)");
  assertSkipped(s, fedUnrelatedTest, "unrelated change (federation)");
}

try {
  rmSync(distFederation, { recursive: true });
} catch {}

// =====================================================================
// Summary
// =====================================================================

console.log(`\n=== Results ===\n`);
if (failures === 0) {
  console.log("All assertions passed. Full roundtrip verified:");
  console.log("  Part 1: webpack library build → chunk extraction → test selection");
  console.log(
    "  Part 2: Module Federation build → parent→child edges → selection through __remote/entry.js",
  );
} else {
  console.error(`${failures} assertion(s) failed.`);
  process.exit(1);
}
