#!/usr/bin/env node
/**
 * Build script for @soll/playwright.
 *
 * Rewrites `-/` root-relative imports to workspace package names,
 * then produces dual-format output:
 * - ESM (.js) + sourcemap (.js.map) via oxc-transform
 * - CJS (.cjs) via esbuild transform
 * - Declarations (.d.ts + .d.cts) via oxc-transform isolatedDeclarations
 */

import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join } from "node:path";
import { transformSync } from "oxc-transform";
import {
  getWorkspacePackages,
  rewriteImportPaths,
  transformToCjs,
} from "@marginallyuseful/soll-build-tools";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const distDir = resolve(__dirname, "dist");

const SOURCE_FILES = [
  "src/index.ts",
  "src/fixture.ts",
  "src/url-filter.ts",
  "src/types.ts",
];

const workspacePackages = getWorkspacePackages(repoRoot);

if (!existsSync(distDir)) {
  mkdirSync(distDir, { recursive: true });
}

for (const file of SOURCE_FILES) {
  const absPath = resolve(__dirname, file);
  const source = readFileSync(absPath, "utf8");

  const rootRelPath = "packages/playwright/" + file;
  const rewritten = rewriteImportPaths(source, rootRelPath, repoRoot, workspacePackages);

  // ESM output + declarations via oxc-transform
  const result = transformSync(absPath, rewritten, {
    sourcemap: true,
    typescript: { declaration: true },
  });

  const stem = basename(file).replace(/\.ts$/, "");
  writeFileSync(join(distDir, stem + ".js"), result.code);
  if (result.map) {
    writeFileSync(join(distDir, stem + ".js.map"), JSON.stringify(result.map));
  }
  if (result.declaration) {
    writeFileSync(join(distDir, stem + ".d.ts"), result.declaration);
    writeFileSync(join(distDir, stem + ".d.cts"), result.declaration);
  }

  // CJS output via esbuild
  const cjsCode = transformToCjs(result.code, stem + ".js");
  writeFileSync(join(distDir, stem + ".cjs"), cjsCode);
}

console.log("==> Build complete.");
