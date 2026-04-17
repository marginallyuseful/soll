#!/usr/bin/env node
/**
 * Build script for @soll/vitest.
 *
 * Rewrites `-/` root-relative imports to workspace package names,
 * then strips types via the TypeScript compiler API.
 */

import { execSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join } from "node:path";
import ts from "typescript";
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

  const result = ts.transpileModule(rewritten, {
    compilerOptions: {
      target: ts.ScriptTarget.ES2020,
      module: ts.ModuleKind.CommonJS,
      esModuleInterop: true,
      sourceMap: true,
      declaration: false,
    },
    fileName: absPath,
  });

  const outName = basename(file).replace(/\.ts$/, ".js");
  const mapName = basename(file).replace(/\.ts$/, ".js.map");
  writeFileSync(join(distDir, outName), result.outputText);
  if (result.sourceMapText) {
    writeFileSync(join(distDir, mapName), result.sourceMapText);
  }
}

console.log("==> Build complete.");
