#!/usr/bin/env node
/**
 * Build script for @soll/jest.
 *
 * 1. Transpiles source .ts files to .js (strips types via TypeScript API)
 * 2. Rewrites `-/` root-relative import paths via shared build-tools
 * 3. Emits .d.ts declarations via tsc --emitDeclarationOnly
 */

import { execSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join } from "node:path";
import ts from "typescript";
import { getWorkspacePackages, rewriteImportPaths } from "@marginallyuseful/soll-build-tools";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const distDir = resolve(__dirname, "dist");

/** Source files to transpile (excludes tests). */
const SOURCE_FILES = [
  "src/index.ts",
  "src/jest-preset.ts",
  "src/sequencer.ts",
  "src/watch-plugin.ts",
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
  const rootRelPath = "packages/jest/" + file;
  const rewritten = rewriteImportPaths(source, rootRelPath, repoRoot, workspacePackages);

  // Strip types using TypeScript's transpileModule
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

// Emit declarations via tsc
console.log("==> Emitting declarations...");
execSync("npx tsc -p tsconfig.build.json", { cwd: __dirname, stdio: "inherit" });

console.log("==> Build complete.");
