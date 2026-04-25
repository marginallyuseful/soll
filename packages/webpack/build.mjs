#!/usr/bin/env node
/**
 * Build script for @marginallyuseful/soll-webpack.
 *
 * 1. Rewrites `-/` root-relative import paths via shared build-tools
 * 2. Produces dual-format output:
 *    - ESM (.js) + sourcemap (.js.map) via oxc-transform
 *    - CJS (.cjs) via esbuild transform
 *    - Declarations (.d.ts + .d.cts) via oxc-transform isolatedDeclarations
 */

import { execSync } from "node:child_process";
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

/** Source files to transpile (excludes tests). */
const SOURCE_FILES = [
  "src/index.ts",
  "src/path-utils.ts",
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
  const rootRelPath = "packages/webpack/" + file;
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

// Ensure crates/napi/dist/index.d.ts exists (required by the -/ path alias at build time).
const napiDir = resolve(__dirname, "..", "..", "crates", "napi");
const napiDts = resolve(napiDir, "dist", "index.d.ts");
if (!existsSync(napiDts)) {
  console.log("==> Generating crates/napi type declarations...");
  execSync("bunx tsc", { cwd: napiDir, stdio: "inherit" });
}

console.log("==> Build complete.");
