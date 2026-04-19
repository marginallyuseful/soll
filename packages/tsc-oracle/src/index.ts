/**
 * tsc-oracle — Ground-truth import graph builder using the TypeScript compiler API.
 *
 * Builds an import graph from a repo's .ts/.tsx files and computes the affected
 * set for a changed file. Used by `cargo xtask check-repo` to compare soll's
 * import graph against the TypeScript compiler's ground truth.
 */

import * as fs from "fs";
import * as path from "path";
import * as os from "os";
import ts from "typescript";

// ---------------------------------------------------------------------------
// Workspace package resolution
// ---------------------------------------------------------------------------

/**
 * A discovered workspace package with its source entry point.
 *
 * Used by `buildWorkspacePackageMap` to provide a fallback resolution path
 * for bare package specifiers that `ts.resolveModuleName` treats as external
 * library imports (i.e., resolved through node_modules symlinks).
 */
export interface WorkspacePackage {
  /** Absolute path to the package directory. */
  dir: string;
  /**
   * Absolute path to the `.ts`/`.tsx` source entry point, if discoverable.
   * `null` when no source entry can be found.
   */
  sourceEntry: string | null;
  /** Raw `exports` map from package.json, if present. */
  exports: Record<string, unknown> | null;
}

const SOURCE_ENTRY_PROBES = [
  "src/index.ts",
  "src/index.tsx",
  "lib/index.ts",
  "lib/index.tsx",
  "index.ts",
  "index.tsx",
];

/**
 * Scans `root` for all workspace `package.json` files and builds a map from
 * package name to its source entry metadata.
 *
 * Skips `node_modules`, `dist`, and `.git` directories. Used by `buildGraph`
 * to resolve cross-package workspace imports to source entry points rather
 * than dist artifacts.
 */
export function buildWorkspacePackageMap(root: string): Map<string, WorkspacePackage> {
  const map = new Map<string, WorkspacePackage>();
  scanForPackages(root, map);
  return map;
}

function scanForPackages(dir: string, map: Map<string, WorkspacePackage>): void {
  let entries: fs.Dirent[];
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }

  const pkgJsonPath = path.join(dir, "package.json");
  if (fs.existsSync(pkgJsonPath)) {
    try {
      const pkgJson = JSON.parse(fs.readFileSync(pkgJsonPath, "utf8")) as Record<string, unknown>;
      if (pkgJson["name"] && typeof pkgJson["name"] === "string") {
        const rawExports =
          pkgJson["exports"] && typeof pkgJson["exports"] === "object"
            ? (pkgJson["exports"] as Record<string, unknown>)
            : null;
        map.set(pkgJson["name"], {
          dir,
          sourceEntry: findSourceEntry(dir, pkgJson),
          exports: rawExports,
        });
      }
    } catch {
      // ignore malformed package.json
    }
  }

  for (const entry of entries) {
    let isDir = entry.isDirectory();
    if (!isDir && entry.isSymbolicLink()) {
      try {
        isDir = fs.statSync(path.join(dir, entry.name)).isDirectory();
      } catch {
        continue;
      }
    }
    if (!isDir) continue;
    if (SKIP_DIRS.has(entry.name)) continue;
    scanForPackages(path.join(dir, entry.name), map);
  }
}

/**
 * Determines the `.ts`/`.tsx` source entry point for a package given its
 * directory and parsed `package.json`.
 *
 * Resolution order mirrors `crates/resolver/src/workspace_util.rs`:
 * 1. `exports["."]` (string or `{types}` condition pointing to a `.ts` file)
 * 2. `types` field
 * 3. `main` field (if it ends in `.ts`/`.tsx`)
 * 4. Probe: `src/index.ts`, `src/index.tsx`, `lib/index.ts`, `lib/index.tsx`, `index.ts`, `index.tsx`
 */
export function findSourceEntry(pkgDir: string, pkgJson: Record<string, unknown>): string | null {
  if (pkgJson["exports"] && typeof pkgJson["exports"] === "object") {
    const exportsMap = pkgJson["exports"] as Record<string, unknown>;
    const dot = exportsMap["."];
    if (dot !== undefined) {
      const entry = resolveExportsEntry(pkgDir, dot);
      if (entry) return entry;
    }
  }

  if (typeof pkgJson["types"] === "string") {
    const candidate = path.join(pkgDir, pkgJson["types"]);
    if (isSourceTs(candidate)) return candidate;
  }

  if (typeof pkgJson["main"] === "string") {
    const candidate = path.join(pkgDir, pkgJson["main"]);
    if (isSourceTs(candidate)) return candidate;
  }

  for (const probe of SOURCE_ENTRY_PROBES) {
    const candidate = path.join(pkgDir, probe);
    if (fs.existsSync(candidate)) return candidate;
  }

  return null;
}

/**
 * Resolves an `exports` map entry value to an absolute `.ts`/`.tsx` path.
 *
 * Handles both string values (`"./src/index.ts"`) and conditional objects
 * (`{ "types": "./src/index.d.ts", "import": "./src/index.ts" }`).
 * Returns `null` when the entry does not resolve to a source TypeScript file.
 */
function resolveExportsEntry(pkgDir: string, entry: unknown): string | null {
  if (typeof entry === "string") {
    const candidate = path.join(pkgDir, entry);
    return isSourceTs(candidate) ? candidate : null;
  }
  if (entry && typeof entry === "object") {
    const obj = entry as Record<string, unknown>;
    for (const key of ["types", "import", "require", "default"]) {
      if (typeof obj[key] === "string") {
        const candidate = path.join(pkgDir, obj[key] as string);
        if (isSourceTs(candidate)) return candidate;
      }
    }
  }
  return null;
}

/** Returns true if `absPath` is an existing `.ts`/`.tsx` source file (not `.d.ts`). */
function isSourceTs(absPath: string): boolean {
  const isTs =
    (absPath.endsWith(".ts") && !absPath.endsWith(".d.ts")) ||
    (absPath.endsWith(".tsx") && !absPath.endsWith(".d.tsx"));
  return isTs && fs.existsSync(absPath);
}

/**
 * Splits a bare module specifier into its package name and subpath.
 *
 * Examples:
 * - `"@scope/name"` → `{ pkgName: "@scope/name", subpath: "." }`
 * - `"@scope/name/sub"` → `{ pkgName: "@scope/name", subpath: "./sub" }`
 * - `"pkg"` → `{ pkgName: "pkg", subpath: "." }`
 * - `"pkg/sub"` → `{ pkgName: "pkg", subpath: "./sub" }`
 */
function splitSpecifier(spec: string): { pkgName: string; subpath: string } {
  if (spec.startsWith("@")) {
    const parts = spec.split("/");
    if (parts.length <= 2) return { pkgName: spec, subpath: "." };
    return { pkgName: `${parts[0]}/${parts[1]}`, subpath: "./" + parts.slice(2).join("/") };
  }
  const slashIdx = spec.indexOf("/");
  if (slashIdx === -1) return { pkgName: spec, subpath: "." };
  return { pkgName: spec.slice(0, slashIdx), subpath: "./" + spec.slice(slashIdx + 1) };
}

/**
 * Resolves a subpath export specifier (e.g. `"./utils"`) against a package's
 * `exports` map, supporting exact matches and `*` wildcard patterns.
 *
 * Returns an absolute `.ts`/`.tsx` path if found, otherwise `null`.
 */
function resolveSubpathFromExports(pkg: WorkspacePackage, subpath: string): string | null {
  if (!pkg.exports) return null;

  const exact = pkg.exports[subpath];
  if (exact !== undefined) {
    return resolveExportsEntry(pkg.dir, exact);
  }

  for (const [pattern, value] of Object.entries(pkg.exports)) {
    if (!pattern.includes("*")) continue;
    const starIdx = pattern.indexOf("*");
    const prefix = pattern.slice(0, starIdx);
    const suffix = pattern.slice(starIdx + 1);
    if (subpath.startsWith(prefix) && subpath.endsWith(suffix)) {
      const wildcard = subpath.slice(prefix.length, subpath.length - suffix.length || undefined);
      if (typeof value === "string") {
        const resolved = value.replace("*", wildcard);
        const candidate = path.join(pkg.dir, resolved);
        if (isSourceTs(candidate)) return candidate;
      }
    }
  }

  return null;
}

/**
 * Probes conventional source locations for a subpath within a package directory.
 *
 * Tries `src/<sub>.ts`, `src/<sub>.tsx`, `src/<sub>/index.ts`, etc.
 * Returns an absolute path if found, otherwise `null`.
 */
function probeSubpath(pkgDir: string, subpath: string): string | null {
  const base = subpath.startsWith("./") ? subpath.slice(2) : subpath;
  const probes = [
    `src/${base}.ts`,
    `src/${base}.tsx`,
    `src/${base}/index.ts`,
    `src/${base}/index.tsx`,
    `${base}.ts`,
    `${base}.tsx`,
  ];
  for (const probe of probes) {
    const candidate = path.join(pkgDir, probe);
    if (fs.existsSync(candidate)) return candidate;
  }
  return null;
}

/**
 * JS-to-TS extension remapping table.
 *
 * Mirrors `crates/resolver/src/extension_probing.rs` `JS_REMAP`. Projects
 * using `moduleResolution: "NodeNext"` or `"bundler"` write `.js` extensions
 * in import specifiers even though the source files are `.ts`.
 */
const JS_REMAP: Array<[string, string[]]> = [
  [".js", [".ts", ".tsx", ".d.ts"]],
  [".jsx", [".tsx", ".d.ts"]],
  [".mjs", [".mts", ".d.mts"]],
  [".cjs", [".cts", ".d.cts"]],
];

/**
 * Resolves a relative import with a JS-family extension to its TypeScript
 * source counterpart.
 *
 * When `ts.resolveModuleName` fails to substitute `.js` → `.ts` (e.g. because
 * it cannot confirm ESM mode from the `package.json` `type` field), this
 * function probes the corresponding `.ts`/`.tsx` file directly on disk.
 *
 * Returns a repo-root-relative path if a match is found in `fileSet`, otherwise `null`.
 */
function resolveJsExtension(
  spec: string,
  containingFile: string,
  root: string,
  fileSet: Set<string>,
  selfRel: string,
): string | null {
  for (const [jsExt, tsExts] of JS_REMAP) {
    if (!spec.endsWith(jsExt)) continue;
    const stem = spec.slice(0, spec.length - jsExt.length);
    const baseDir = path.dirname(containingFile);

    for (const tsExt of tsExts) {
      const candidate = path.join(baseDir, stem + tsExt);
      const rel = path.relative(root, candidate);
      if (fileSet.has(rel) && rel !== selfRel) return rel;
    }

    // Also try index files for .js (e.g. `./utils/index.js` → `utils/index.ts`)
    if (jsExt === ".js") {
      const stemPath = path.join(baseDir, stem);
      for (const index of ["index.ts", "index.tsx"]) {
        const candidate = path.join(stemPath, index);
        const rel = path.relative(root, candidate);
        if (fileSet.has(rel) && rel !== selfRel) return rel;
      }
    }

    // Had a JS ext but no TS match — don't fall through.
    return null;
  }
  return null;
}

/**
 * Resolves a bare package specifier to an in-repo source file using the
 * workspace package map.
 *
 * Used as a fallback when `ts.resolveModuleName` marks a resolution as an
 * external library import (which happens for workspace packages resolved
 * through node_modules symlinks).
 *
 * Returns a repo-root-relative path if the specifier maps to a known
 * workspace package source entry that is present in `fileSet`, otherwise `null`.
 */
function resolveWorkspaceSpecifier(
  spec: string,
  workspaceMap: Map<string, WorkspacePackage>,
  root: string,
  fileSet: Set<string>,
  selfRel: string,
): string | null {
  const { pkgName, subpath } = splitSpecifier(spec);
  const pkg = workspaceMap.get(pkgName);
  if (!pkg) return null;

  let targetAbs: string | null = null;

  if (subpath === ".") {
    targetAbs = pkg.sourceEntry;
  } else {
    targetAbs = resolveSubpathFromExports(pkg, subpath) ?? probeSubpath(pkg.dir, subpath);
  }

  if (!targetAbs) return null;
  const rel = path.relative(root, targetAbs);
  return fileSet.has(rel) && rel !== selfRel ? rel : null;
}

// ---------------------------------------------------------------------------
// CLI argument parsing
// ---------------------------------------------------------------------------

/** Parsed CLI arguments for the tsc-oracle tool. */
export interface CliArgs {
  root: string;
  changed: string;
  excludePrefixes: string[];
}

/**
 * Parses CLI arguments for the tsc-oracle tool.
 *
 * Accepts `--root`, `--changed`, and repeatable `--exclude-prefix` flags.
 * Exits with status 1 if required arguments are missing.
 */
export function parseArgs(args: string[]): CliArgs {
  let root = "";
  let changed = "";
  const excludePrefixes: string[] = [];

  for (let i = 0; i < args.length; i++) {
    switch (args[i]) {
      case "--root":
        if (i + 1 >= args.length) {
          process.stderr.write("Error: --root requires a value\n");
          process.exit(1);
        }
        root = args[++i] ?? "";
        break;
      case "--changed":
        if (i + 1 >= args.length) {
          process.stderr.write("Error: --changed requires a value\n");
          process.exit(1);
        }
        changed = args[++i] ?? "";
        break;
      case "--exclude-prefix":
        if (i + 1 >= args.length) {
          process.stderr.write("Error: --exclude-prefix requires a value\n");
          process.exit(1);
        }
        excludePrefixes.push(args[++i] ?? "");
        break;
    }
  }

  if (!root || !changed) {
    process.stderr.write(
      "Usage: tsc-oracle --root <path> --changed <rel-path> [--exclude-prefix <prefix>]...\n",
    );
    process.exit(1);
  }

  return { root: path.resolve(root), changed, excludePrefixes };
}

// ---------------------------------------------------------------------------
// File collection
// ---------------------------------------------------------------------------

const SKIP_DIRS = new Set(["node_modules", "dist", ".git"]);

/**
 * Recursively collects all `.ts` and `.tsx` source files under `root`.
 *
 * Excludes `.d.ts` and `.d.tsx` declaration files, `node_modules`, `dist`,
 * `.git`, and any paths starting with a prefix in `excludePrefixes`.
 * Returns paths sorted lexicographically as repo-root-relative strings.
 */
export function collectTsFiles(root: string, excludePrefixes: string[]): string[] {
  const files: string[] = [];
  collectRecursive(root, root, excludePrefixes, files);
  files.sort();
  return files;
}

function collectRecursive(
  root: string,
  dir: string,
  excludePrefixes: string[],
  out: string[],
): void {
  let entries: fs.Dirent[];
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return;
  }

  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    const rel = path.relative(root, full);

    if (excludePrefixes.some((p) => rel.startsWith(p))) {
      continue;
    }

    // Follow symlinks: use stat (not lstat) to resolve the target type.
    let isDir = entry.isDirectory();
    let isFile = entry.isFile();
    if (entry.isSymbolicLink()) {
      try {
        const st = fs.statSync(full);
        isDir = st.isDirectory();
        isFile = st.isFile();
      } catch {
        continue; // broken symlink — skip
      }
    }

    if (isDir) {
      if (SKIP_DIRS.has(entry.name)) continue;
      collectRecursive(root, full, excludePrefixes, out);
    } else if (isFile) {
      const name = entry.name;
      const isTs = name.endsWith(".ts") && !name.endsWith(".d.ts");
      const isTsx = name.endsWith(".tsx") && !name.endsWith(".d.tsx");
      if (isTs || isTsx) {
        out.push(rel);
      }
    }
  }
}

// ---------------------------------------------------------------------------
// tsconfig.json resolution (cached per directory)
// ---------------------------------------------------------------------------

const tsconfigCache = new Map<string, ts.CompilerOptions | null>();

/**
 * Finds and parses the nearest `tsconfig.json` for `filePath`, walking up to `root`.
 *
 * Results are cached per directory to avoid redundant disk reads.
 * Returns an empty options object when no tsconfig is found.
 */
export function findTsConfig(filePath: string, root: string): ts.CompilerOptions {
  let dir = path.dirname(filePath);

  while (true) {
    const cached = tsconfigCache.get(dir);
    if (cached !== undefined) {
      return cached ?? {};
    }

    const candidate = path.join(dir, "tsconfig.json");
    try {
      const text = fs.readFileSync(candidate, "utf8");
      const { config } = ts.parseConfigFileTextToJson(candidate, text);
      const parsed = ts.parseJsonConfigFileContent(config, ts.sys, dir);
      tsconfigCache.set(dir, parsed.options);
      return parsed.options;
    } catch {
      // No tsconfig here, walk up.
    }

    if (dir === root || dir === path.dirname(dir)) {
      tsconfigCache.set(dir, null);
      return {};
    }

    dir = path.dirname(dir);
  }
}

// ---------------------------------------------------------------------------
// Import extraction
// ---------------------------------------------------------------------------

/**
 * Extracts all module specifiers from a TypeScript source file.
 *
 * Captures static `import … from`, `export … from`, and dynamic `import(…)`
 * calls where the specifier is a string literal. Computed specifiers are ignored.
 */
export function extractImports(sourceFile: ts.SourceFile): string[] {
  const specifiers: string[] = [];

  function visit(node: ts.Node) {
    // import ... from "specifier"
    if (
      ts.isImportDeclaration(node) &&
      node.moduleSpecifier &&
      ts.isStringLiteral(node.moduleSpecifier)
    ) {
      specifiers.push(node.moduleSpecifier.text);
    }
    // export ... from "specifier"
    if (
      ts.isExportDeclaration(node) &&
      node.moduleSpecifier &&
      ts.isStringLiteral(node.moduleSpecifier)
    ) {
      specifiers.push(node.moduleSpecifier.text);
    }
    // dynamic import("specifier")
    const firstArg = ts.isCallExpression(node) ? node.arguments[0] : undefined;
    if (
      ts.isCallExpression(node) &&
      node.expression.kind === ts.SyntaxKind.ImportKeyword &&
      firstArg !== undefined &&
      ts.isStringLiteral(firstArg)
    ) {
      specifiers.push(firstArg.text);
    }

    ts.forEachChild(node, visit);
  }

  visit(sourceFile);
  return specifiers;
}

// ---------------------------------------------------------------------------
// Graph building
// ---------------------------------------------------------------------------

/** The JSON output contract produced by the oracle and consumed by `check_repo.rs`. */
export interface OracleOutput {
  /** Forward edges: source → sorted list of targets (all repo-root-relative). */
  edges: Record<string, string[]>;
  /** Files affected by the changed file (BFS on reverse edges). */
  affected: string[];
  /** All source files included in the graph, sorted. */
  files: string[];
}

/**
 * Builds a ground-truth import graph for the given set of source files.
 *
 * For each file, parses it with the TypeScript compiler and resolves each
 * import specifier using `ts.resolveModuleName` with the nearest tsconfig.
 * External library imports that resolve outside the file set are re-attempted
 * via the workspace package map, so cross-package workspace imports are
 * included even when they are flagged as external by TypeScript.
 *
 * @param root       Absolute path to the repository root.
 * @param relFiles   Repo-root-relative paths of all source files to include.
 * @param changedRel Repo-root-relative path of the changed file for affected-set BFS.
 */
export function buildGraph(root: string, relFiles: string[], changedRel: string): OracleOutput {
  const fileSet = new Set(relFiles);
  const workspaceMap = buildWorkspacePackageMap(root);
  const edges: Record<string, string[]> = {};
  const reverseEdges: Record<string, string[]> = {};

  for (const rel of relFiles) {
    edges[rel] = [];
  }

  for (const rel of relFiles) {
    const absPath = path.join(root, rel);
    let source: string;
    try {
      source = fs.readFileSync(absPath, "utf8");
    } catch {
      continue;
    }

    const scriptKind = absPath.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
    const sourceFile = ts.createSourceFile(
      absPath,
      source,
      ts.ScriptTarget.Latest,
      true,
      scriptKind,
    );
    const specifiers = extractImports(sourceFile);
    const compilerOptions = findTsConfig(absPath, root);

    const targets = new Set<string>();

    for (const spec of specifiers) {
      let targetRel: string | null = null;

      const resolved = ts.resolveModuleName(spec, absPath, compilerOptions, ts.sys);
      if (resolved.resolvedModule && !resolved.resolvedModule.isExternalLibraryImport) {
        const resolvedAbs = resolved.resolvedModule.resolvedFileName;
        const resolvedRel = path.relative(root, resolvedAbs);
        if (fileSet.has(resolvedRel) && resolvedRel !== rel) {
          targetRel = resolvedRel;
        }
      }

      // Workspace source-entry fallback: when tsc resolves to a dist artifact
      // or flags the import as external (node_modules symlink), re-resolve
      // using the workspace package map to find the source entry point.
      if (targetRel === null && !spec.startsWith(".")) {
        targetRel = resolveWorkspaceSpecifier(spec, workspaceMap, root, fileSet, rel);
      }

      // JS-extension fallback: NodeNext/Node16 projects import `.js` files
      // that map to `.ts` source files. `ts.resolveModuleName` only performs
      // this substitution when it can confirm ESM mode from the package.json
      // `type` field; it silently fails for CJS-defaulting contexts. Mirror
      // soll's `JS_REMAP` table and probe the TS counterparts directly.
      if (targetRel === null && spec.startsWith(".")) {
        targetRel = resolveJsExtension(spec, absPath, root, fileSet, rel);
      }

      if (targetRel !== null) {
        targets.add(targetRel);
      }
    }

    const sorted = [...targets].sort();
    edges[rel] = sorted;

    for (const target of sorted) {
      if (!reverseEdges[target]) reverseEdges[target] = [];
      reverseEdges[target].push(rel);
    }
  }

  const affected = computeAffected(changedRel, reverseEdges, fileSet);

  return {
    edges,
    affected: [...affected].sort(),
    files: relFiles,
  };
}

function computeAffected(
  changedRel: string,
  reverseEdges: Record<string, string[]>,
  fileSet: Set<string>,
): Set<string> {
  const visited = new Set<string>();

  if (!fileSet.has(changedRel)) {
    return visited;
  }

  const queue = [changedRel];
  visited.add(changedRel);

  while (queue.length > 0) {
    const current = queue.shift()!;
    for (const dep of reverseEdges[current] ?? []) {
      if (!visited.has(dep)) {
        visited.add(dep);
        queue.push(dep);
      }
    }
  }

  return visited;
}

/**
 * Creates a temporary directory, writes the given files into it, and returns the root path.
 *
 * Intended for test fixtures only. The caller is responsible for cleanup.
 */
export function createTempFixture(files: Record<string, string>): string {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "tsc-oracle-test-"));
  for (const [rel, content] of Object.entries(files)) {
    const abs = path.join(root, rel);
    fs.mkdirSync(path.dirname(abs), { recursive: true });
    fs.writeFileSync(abs, content);
  }
  return root;
}
