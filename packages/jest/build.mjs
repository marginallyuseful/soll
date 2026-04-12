#!/usr/bin/env node
/**
 * Build script for @soll/jest.
 *
 * 1. Transpiles source .ts files to .js (strips types via TypeScript API)
 * 2. Rewrites `-/` root-relative import paths to file-relative .js paths
 * 3. Emits .d.ts declarations via tsc --emitDeclarationOnly
 */

import { execSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync, existsSync, readdirSync } from "node:fs";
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
 * Map from workspace directory prefixes to published package names.
 * When a `-/` import resolves into one of these directories, it is
 * rewritten to the package name (bare specifier) instead of a relative path.
 */
const WORKSPACE_PACKAGES = (() => {
  const map = new Map();
  const patterns = ["packages/*", "crates/napi"];
  for (const pattern of patterns) {
    const base = pattern.replace("/*", "");
    const dirs = pattern.includes("*")
      ? readdirSync(resolve(repoRoot, base), { withFileTypes: true })
          .filter(d => d.isDirectory())
          .map(d => join(base, d.name))
      : [base];
    for (const dir of dirs) {
      const pkgPath = resolve(repoRoot, dir, "package.json");
      try {
        const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
        if (pkg.name && !pkg.private) {
          map.set(dir + "/", pkg.name);
        }
      } catch { /* no package.json */ }
    }
  }
  return map;
})();

/**
 * Rewrites `-/<root-relative-path>.ts` import specifiers.
 *
 * If the path points into a workspace package, rewrites to the bare
 * package name (e.g. `@marginallyuseful/soll-native`).
 * Otherwise rewrites to a file-relative `.js` path.
 */
function rewriteImportPaths(source, sourceFileRootRel) {
  const sourceDir = dirname(resolve(repoRoot, sourceFileRootRel));

  return source.replace(
    /(from\s+|require\.resolve\s*\(\s*|require\s*\(\s*)(["'])-\/(.*?\.ts)\2/g,
    (_match, prefix, quote, rootRelPath) => {
      // Check if this path maps to a workspace package
      for (const [dirPrefix, pkgName] of WORKSPACE_PACKAGES) {
        if (rootRelPath.startsWith(dirPrefix)) {
          return `${prefix}${quote}${pkgName}${quote}`;
        }
      }
      // Fall back to relative path rewrite
      const targetAbs = resolve(repoRoot, rootRelPath);
      let rel = relative(sourceDir, targetAbs);
      if (!rel.startsWith(".")) {
        rel = "./" + rel;
      }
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
