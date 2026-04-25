/**
 * Shared build utilities for soll workspace packages.
 *
 * Provides import-path rewriting for the `-/` root-relative alias used
 * across the monorepo. Each package's build script imports these helpers
 * instead of duplicating the rewriting logic.
 */

import { readFileSync, readdirSync } from "node:fs";
import { resolve, relative, dirname, join } from "node:path";
import { transformSync as esbuildTransformSync } from "esbuild";

/**
 * Builds a map from workspace directory prefixes to published package names.
 *
 * Scans `packages/*` and `crates/napi` for `package.json` files. Any
 * non-private package is registered so that `-/` imports resolving into
 * its directory are rewritten to bare specifiers.
 *
 * @param {string} repoRoot Absolute path to the repository root.
 * @returns {Map<string, string>} Map of `"dir/"` → package name.
 */
export function getWorkspacePackages(repoRoot) {
  const map = new Map();
  const patterns = ["packages/*", "crates/napi"];
  for (const pattern of patterns) {
    const base = pattern.replace("/*", "");
    const dirs = pattern.includes("*")
      ? readdirSync(resolve(repoRoot, base), { withFileTypes: true })
          .filter((d) => d.isDirectory())
          .map((d) => join(base, d.name))
      : [base];
    for (const dir of dirs) {
      const pkgPath = resolve(repoRoot, dir, "package.json");
      try {
        const pkg = JSON.parse(readFileSync(pkgPath, "utf8"));
        if (pkg.name && !pkg.private) {
          map.set(dir + "/", pkg.name);
        }
      } catch {
        /* no package.json */
      }
    }
  }
  return map;
}

/**
 * Rewrites `-/<root-relative-path>.ts` import specifiers in source code.
 *
 * If the resolved path falls inside a workspace package, the import is
 * rewritten to the bare package name (e.g. `@marginallyuseful/soll-native`).
 * Otherwise it becomes a file-relative `.js` path.
 *
 * @param {string} source             Source code to transform.
 * @param {string} sourceFileRootRel  Root-relative path of the source file (e.g. `"packages/jest/src/index.ts"`).
 * @param {string} repoRoot           Absolute path to the repository root.
 * @param {Map<string, string>} workspacePackages  Result of {@link getWorkspacePackages}.
 * @returns {string} Transformed source code.
 */
export function rewriteImportPaths(source, sourceFileRootRel, repoRoot, workspacePackages) {
  const sourceDir = dirname(resolve(repoRoot, sourceFileRootRel));

  // Rewrite root-relative `-/` imports to workspace package names or relative .js paths.
  let result = source.replace(
    /(from\s+|require\.resolve\s*\(\s*|require\s*\(\s*)(["'])-\/(.*?\.ts)\2/g,
    (_match, prefix, quote, rootRelPath) => {
      // Check if this path maps to a workspace package
      for (const [dirPrefix, pkgName] of workspacePackages) {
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
    },
  );

  // Rewrite local relative `.ts` imports to `.js` so dist output works under Node ESM and CJS.
  result = result.replace(
    /(from\s+|require\.resolve\s*\(\s*|require\s*\(\s*)(["'])(\.\.?\/.*?)\.ts\2/g,
    (_match, prefix, quote, pathWithoutExt) => {
      return `${prefix}${quote}${pathWithoutExt}.js${quote}`;
    },
  );

  return result;
}

/**
 * Converts ESM JavaScript source code to CommonJS format.
 *
 * Uses esbuild's transformSync to convert `import`/`export` statements
 * to `require`/`module.exports`. Handles `import.meta.url` → `__filename`
 * conversion automatically.
 *
 * @param {string} esmCode  ESM JavaScript source code (already type-stripped).
 * @param {string} filename Source filename for error messages (e.g. `"index.js"`).
 * @returns {string} CJS JavaScript source code.
 */
export function transformToCjs(esmCode, filename) {
  const result = esbuildTransformSync(esmCode, {
    format: "cjs",
    platform: "node",
    sourcefile: filename,
  });
  // esbuild's transformSync (unlike buildSync) lacks file context, so it
  // converts `import.meta` to an empty object `const import_meta = {}`.
  // Patch it to provide a proper file URL derived from `__filename` so that
  // patterns like `createRequire(import.meta.url)` work in CJS output.
  return result.code.replace(
    "const import_meta = {};",
    'const import_meta = { url: require("url").pathToFileURL(__filename).href };',
  );
}
