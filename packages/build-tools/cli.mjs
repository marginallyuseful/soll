#!/usr/bin/env node
/**
 * Shared build CLI for soll workspace packages.
 *
 * Reads the package's `build.files` field from package.json to determine
 * which source files to transpile. Produces dual-format output:
 * - ESM (.js) + sourcemap (.js.map) via oxc-transform
 * - CJS (.cjs) via esbuild transform
 * - Declarations (.d.ts + .d.cts) via oxc-transform isolatedDeclarations
 *
 * Usage (from any package's `scripts.build`):
 *   "build": "soll-build"
 *
 * Or manually:
 *   node packages/build-tools/cli.mjs [--cwd <dir>]
 *
 * The package.json must contain a `build` section:
 *   { "build": { "files": ["src/index.ts", "src/other.ts"] } }
 */

import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, basename, join, relative } from "node:path";
import { transformSync } from "oxc-transform";
import { getWorkspacePackages, rewriteImportPaths, transformToCjs } from "./index.mjs";

// Parse --cwd flag or use process.cwd().
const args = process.argv.slice(2);
const cwdIdx = args.indexOf("--cwd");
const pkgDir = cwdIdx >= 0 && args[cwdIdx + 1] ? resolve(args[cwdIdx + 1]) : process.cwd();

// Locate repo root (walk up to find .git).
let repoRoot = pkgDir;
while (repoRoot !== "/" && !existsSync(join(repoRoot, ".git"))) {
  repoRoot = resolve(repoRoot, "..");
}
if (!existsSync(join(repoRoot, ".git"))) {
  console.error("soll-build: could not find repository root (.git)");
  process.exit(1);
}

// Read package.json for build config.
const pkgJsonPath = join(pkgDir, "package.json");
if (!existsSync(pkgJsonPath)) {
  console.error(`soll-build: no package.json in ${pkgDir}`);
  process.exit(1);
}

const pkg = JSON.parse(readFileSync(pkgJsonPath, "utf8"));
const sourceFiles = pkg.build?.files;

if (!sourceFiles || !Array.isArray(sourceFiles) || sourceFiles.length === 0) {
  console.error(`soll-build: package.json must have a "build.files" array listing source files`);
  process.exit(1);
}

const distDir = join(pkgDir, "dist");
const pkgRootRel = relative(repoRoot, pkgDir).split("\\").join("/");
const workspacePackages = getWorkspacePackages(repoRoot);

if (!existsSync(distDir)) {
  mkdirSync(distDir, { recursive: true });
}

for (const file of sourceFiles) {
  const absPath = resolve(pkgDir, file);
  const source = readFileSync(absPath, "utf8");

  const rootRelPath = pkgRootRel + "/" + file;
  const rewritten = rewriteImportPaths(source, rootRelPath, repoRoot, workspacePackages);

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

  const cjsCode = transformToCjs(result.code, stem + ".js");
  writeFileSync(join(distDir, stem + ".cjs"), cjsCode);
}

console.log("==> Build complete.");
