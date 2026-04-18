#!/usr/bin/env node
/**
 * Build script for @soll/vitest.
 *
 * Rewrites `-/` root-relative imports to workspace package names,
 * then strips types and emits .d.ts declarations via oxc-transform (isolatedDeclarations).
 */

import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join } from "node:path";
import { transformSync } from "oxc-transform";
import { getWorkspacePackages, rewriteImportPaths } from "@marginallyuseful/soll-build-tools";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const distDir = resolve(__dirname, "dist");

const SOURCE_FILES = [
  "src/index.ts",
  "src/sequencer.ts",
];

const workspacePackages = getWorkspacePackages(repoRoot);

if (!existsSync(distDir)) {
  mkdirSync(distDir, { recursive: true });
}

for (const file of SOURCE_FILES) {
  const absPath = resolve(__dirname, file);
  const source = readFileSync(absPath, "utf8");

  const rootRelPath = "packages/vitest/" + file;
  const rewritten = rewriteImportPaths(source, rootRelPath, repoRoot, workspacePackages);

  // Strip types and emit declarations using oxc-transform
  const result = transformSync(absPath, rewritten, {
    sourcemap: true,
    typescript: { declaration: true },
  });

  const outName = basename(file).replace(/\.ts$/, ".js");
  const mapName = basename(file).replace(/\.ts$/, ".js.map");
  const dtsName = basename(file).replace(/\.ts$/, ".d.ts");
  writeFileSync(join(distDir, outName), result.code);
  if (result.map) {
    writeFileSync(join(distDir, mapName), JSON.stringify(result.map));
  }
  if (result.declaration) {
    writeFileSync(join(distDir, dtsName), result.declaration);
  }
}

console.log("==> Build complete.");
