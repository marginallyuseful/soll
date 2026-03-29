#!/usr/bin/env -S deno run --allow-read --allow-env
/**
 * tsc-oracle — Ground-truth import graph builder using the TypeScript compiler API.
 *
 * Builds an import graph from a repo's .ts files and computes the affected set
 * for a changed file, outputting JSON to stdout.
 *
 * Usage:
 *   deno run --allow-read --allow-env tools/tsc-oracle.ts \
 *     --root <path> --changed <rel-path> [--exclude-prefix <prefix>]...
 *
 * Output JSON:
 *   { edges: Record<string, string[]>, affected: string[], files: string[] }
 *   All paths are repo-root-relative.
 */

import ts from "npm:typescript@5";
import * as path from "jsr:@std/path";

// ---------------------------------------------------------------------------
// CLI argument parsing
// ---------------------------------------------------------------------------

interface CliArgs {
  root: string;
  changed: string;
  excludePrefixes: string[];
}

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
    console.error("Usage: tsc-oracle --root <path> --changed <rel-path> [--exclude-prefix <prefix>]...");
    Deno.exit(1);
  }

  return { root: path.resolve(root), changed, excludePrefixes };
}

// ---------------------------------------------------------------------------
// File collection
// ---------------------------------------------------------------------------

const SKIP_DIRS = new Set(["node_modules", "dist", ".git"]);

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
  let entries: Iterable<Deno.DirEntry>;
  try {
    entries = Deno.readDirSync(dir);
  } catch {
    return;
  }

  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    const rel = path.relative(root, full);

    if (excludePrefixes.some((p) => rel.startsWith(p))) {
      continue;
    }

    if (entry.isDirectory) {
      if (SKIP_DIRS.has(entry.name)) continue;
      collectRecursive(root, full, excludePrefixes, out);
    } else if (entry.isFile) {
      if (entry.name.endsWith(".ts") && !entry.name.endsWith(".d.ts") && !entry.name.endsWith(".tsx")) {
        out.push(rel);
      }
    }
  }
}

// ---------------------------------------------------------------------------
// tsconfig.json resolution (cached per directory)
// ---------------------------------------------------------------------------

const tsconfigCache = new Map<string, ts.CompilerOptions | null>();

export function findTsConfig(filePath: string, root: string): ts.CompilerOptions {
  let dir = path.dirname(filePath);

  while (true) {
    const cached = tsconfigCache.get(dir);
    if (cached !== undefined) {
      return cached ?? {};
    }

    const candidate = path.join(dir, "tsconfig.json");
    try {
      const text = Deno.readTextFileSync(candidate);
      const { config } = ts.parseConfigFileTextToJson(candidate, text);
      const parsed = ts.parseJsonConfigFileContent(config, ts.sys!, dir);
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

export function extractImports(sourceFile: ts.SourceFile): string[] {
  const specifiers: string[] = [];

  function visit(node: ts.Node) {
    // import ... from "specifier"
    if (ts.isImportDeclaration(node) && node.moduleSpecifier && ts.isStringLiteral(node.moduleSpecifier)) {
      specifiers.push(node.moduleSpecifier.text);
    }
    // export ... from "specifier"
    if (ts.isExportDeclaration(node) && node.moduleSpecifier && ts.isStringLiteral(node.moduleSpecifier)) {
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

export interface OracleOutput {
  edges: Record<string, string[]>;
  affected: string[];
  files: string[];
}

export function buildGraph(
  root: string,
  relFiles: string[],
  changedRel: string,
): OracleOutput {
  const fileSet = new Set(relFiles);
  const edges: Record<string, string[]> = {};
  // Reverse edges for affected-set BFS.
  const reverseEdges: Record<string, string[]> = {};

  for (const rel of relFiles) {
    edges[rel] = [];
  }

  for (const rel of relFiles) {
    const absPath = path.join(root, rel);
    let source: string;
    try {
      source = Deno.readTextFileSync(absPath);
    } catch {
      continue;
    }

    const sourceFile = ts.createSourceFile(absPath, source, ts.ScriptTarget.Latest, true);
    const specifiers = extractImports(sourceFile);
    const compilerOptions = findTsConfig(absPath, root);

    const targets = new Set<string>();

    for (const spec of specifiers) {
      const resolved = ts.resolveModuleName(spec, absPath, compilerOptions, ts.sys!);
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

  // BFS on reverse edges from the changed file.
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

// ---------------------------------------------------------------------------
// Main
// ---------------------------------------------------------------------------

if (import.meta.main) {
  const cliArgs = parseArgs(Deno.args);
  const files = collectTsFiles(cliArgs.root, cliArgs.excludePrefixes);
  const output = buildGraph(cliArgs.root, files, cliArgs.changed);
  console.log(JSON.stringify(output));
}
