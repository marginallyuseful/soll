#!/usr/bin/env node
/**
 * Build script for @file-scopr/jest.
 *
 * 1. Transpiles source .ts files to .js (strips types via TypeScript API)
 * 2. Rewrites `-/` root-relative import paths to file-relative .js paths
 * 3. Emits .d.ts declarations via tsc --emitDeclarationOnly
 */

import { execSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve, relative, dirname, basename, join } from "node:path";
import ts from "typescript";

const __dirname = new URL(".", import.meta.url).pathname;
const repoRoot = resolve(__dirname, "..", "..");
const srcDir = resolve(__dirname, "src");
const distDir = resolve(__dirname, "dist");

/** Source files to transpile (excludes tests). */
const SOURCE_FILES = [
  "src/index.ts",
  "src/jest-preset.ts",
  "src/sequencer.ts",
  "src/watch-plugin.ts",
];

/**
 * Rewrites `-/<root-relative-path>.ts` import specifiers to file-relative
 * `.js` paths, computed from the importing file's location.
 */
function rewriteImportPaths(source, sourceFileRootRel) {
  const sourceDir = dirname(resolve(repoRoot, sourceFileRootRel));

  return source.replace(
    /(from\s+|require\.resolve\s*\(\s*|require\s*\(\s*)(["'])-\/(.*?\.ts)\2/g,
    (_match, prefix, quote, rootRelPath) => {
      const targetAbs = resolve(repoRoot, rootRelPath);
      let rel = relative(sourceDir, targetAbs);
      // Ensure ./ prefix for same-directory imports
      if (!rel.startsWith(".")) {
        rel = "./" + rel;
      }
      // Replace .ts extension with .js
      rel = rel.replace(/\.ts$/, ".js");
      return `${prefix}${quote}${rel}${quote}`;
    }
  );
}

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
  const rewritten = rewriteImportPaths(source, rootRelPath);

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
