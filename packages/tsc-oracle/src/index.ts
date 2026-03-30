/**
 * tsc-oracle — Ground-truth import graph builder using the TypeScript compiler API.
 *
 * Builds an import graph from a repo's .ts/.tsx files and computes the affected
 * set for a changed file. Used by `cargo xtask check-repo` to compare filescope's
 * import graph against the TypeScript compiler's ground truth.
 */

import * as fs from "fs";
import * as path from "path";
import * as os from "os";
import ts from "typescript";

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
        root = args[++i];
        break;
      case "--changed":
        changed = args[++i];
        break;
      case "--exclude-prefix":
        excludePrefixes.push(args[++i]);
        break;
    }
  }

  if (!root || !changed) {
    process.stderr.write(
      "Usage: tsc-oracle --root <path> --changed <rel-path> [--exclude-prefix <prefix>]...\n"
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
  out: string[]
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

    if (entry.isDirectory()) {
      if (SKIP_DIRS.has(entry.name)) continue;
      collectRecursive(root, full, excludePrefixes, out);
    } else if (entry.isFile()) {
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
    if (
      ts.isCallExpression(node) &&
      node.expression.kind === ts.SyntaxKind.ImportKeyword &&
      node.arguments.length > 0 &&
      ts.isStringLiteral(node.arguments[0])
    ) {
      specifiers.push((node.arguments[0] as ts.StringLiteral).text);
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
 * External library imports are excluded — only intra-repo edges are recorded.
 *
 * @param root       Absolute path to the repository root.
 * @param relFiles   Repo-root-relative paths of all source files to include.
 * @param changedRel Repo-root-relative path of the changed file for affected-set BFS.
 */
export function buildGraph(
  root: string,
  relFiles: string[],
  changedRel: string
): OracleOutput {
  const fileSet = new Set(relFiles);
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
    const sourceFile = ts.createSourceFile(absPath, source, ts.ScriptTarget.Latest, true, scriptKind);
    const specifiers = extractImports(sourceFile);
    const compilerOptions = findTsConfig(absPath, root);

    const targets = new Set<string>();

    for (const spec of specifiers) {
      const resolved = ts.resolveModuleName(spec, absPath, compilerOptions, ts.sys);
      if (resolved.resolvedModule && !resolved.resolvedModule.isExternalLibraryImport) {
        const resolvedAbs = resolved.resolvedModule.resolvedFileName;
        const resolvedRel = path.relative(root, resolvedAbs);
        if (fileSet.has(resolvedRel) && resolvedRel !== rel) {
          targets.add(resolvedRel);
        }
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
  fileSet: Set<string>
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
