#!/usr/bin/env node
/**
 * Build script for @soll/tsc-oracle.
 *
 * 1. Rewrites `-/` root-relative import paths via shared build-tools
 * 2. Strips types and emits .d.ts declarations via oxc-transform (isolatedDeclarations)
 */

import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join } from "node:path";
import { transformSync } from "oxc-transform";
import { getWorkspacePackages, rewriteImportPaths } from "@marginallyuseful/soll-build-tools";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const distDir = resolve(__dirname, "dist");

/** Source files to transpile (excludes tests). */
const SOURCE_FILES = [
  "src/cli.ts",
  "src/index.ts",
];

const workspacePackages = getWorkspacePackages(repoRoot);

// Ensure dist directory exists
if (!existsSync(distDir)) {
  mkdirSync(distDir, { recursive: true });
}

// Transpile each source file
for (const file of SOURCE_FILES) {
  const absPath = resolve(__dirname, file);
  const source = readFileSync(absPath, "utf8");

  // Rewrite -/ paths before transpilation
  const rootRelPath = "packages/tsc-oracle/" + file;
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
