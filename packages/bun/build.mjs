#!/usr/bin/env node
/**
 * Build script for @soll/bun.
 *
 * Rewrites `-/` root-relative imports to workspace package names,
 * then strips types via the TypeScript compiler API.
 */

import { execSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join } from "node:path";
import { transformSync } from "oxc-transform";
import { getWorkspacePackages, rewriteImportPaths } from "@marginallyuseful/soll-build-tools";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const distDir = resolve(__dirname, "dist");

const SOURCE_FILES = [
  "src/index.ts",
  "src/preload.ts",
];

const workspacePackages = getWorkspacePackages(repoRoot);

if (!existsSync(distDir)) {
  mkdirSync(distDir, { recursive: true });
}

for (const file of SOURCE_FILES) {
  const absPath = resolve(__dirname, file);
  const source = readFileSync(absPath, "utf8");

  const rootRelPath = "packages/bun/" + file;
  const rewritten = rewriteImportPaths(source, rootRelPath, repoRoot, workspacePackages);

  // Strip types using oxc-transform
  const result = transformSync(absPath, rewritten, { sourcemap: true });

  const outName = basename(file).replace(/\.ts$/, ".js");
  const mapName = basename(file).replace(/\.ts$/, ".js.map");
  writeFileSync(join(distDir, outName), result.code);
  if (result.map) {
    writeFileSync(join(distDir, mapName), JSON.stringify(result.map));
  }
}

console.log("==> Build complete.");
