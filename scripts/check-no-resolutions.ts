#!/usr/bin/env bun
/**
 * R9 validator: fails if any in-scope `package.json` declares
 * `resolutions` or `overrides`.
 *
 * In-scope set is derived from the root `package.json`'s `workspaces`
 * field (plus the root itself). Spikes and node_modules are never
 * in scope.
 *
 * Usage:
 *   bun scripts/check-no-resolutions.ts [--root <dir>] [--json]
 *
 * Exit codes:
 *   0 — no violations
 *   1 — at least one violation (or fatal error)
 */

import { parseArgs } from "node:util";
import { resolve, relative } from "node:path";
import { Glob } from "bun";

interface Violation {
  file: string;
  key: "resolutions" | "overrides";
}

interface JsonOutput {
  violations: Violation[];
}

const FORBIDDEN_KEYS = ["resolutions", "overrides"] as const;

async function readPackageJson(absPath: string): Promise<Record<string, unknown> | null> {
  const file = Bun.file(absPath);
  if (!(await file.exists())) return null;
  try {
    return JSON.parse(await file.text()) as Record<string, unknown>;
  } catch {
    return null;
  }
}

async function resolveWorkspaceManifests(rootDir: string): Promise<string[]> {
  const rootManifestPath = resolve(rootDir, "package.json");
  const rootManifest = await readPackageJson(rootManifestPath);
  const out: string[] = [rootManifestPath];

  if (rootManifest && Array.isArray(rootManifest.workspaces)) {
    for (const pattern of rootManifest.workspaces as string[]) {
      const glob = new Glob(`${pattern}/package.json`);
      for await (const match of glob.scan({ cwd: rootDir, absolute: false })) {
        out.push(resolve(rootDir, match));
      }
    }
  }

  return out;
}

async function checkManifest(absPath: string): Promise<Violation[]> {
  const manifest = await readPackageJson(absPath);
  if (!manifest) return [];
  const found: Violation[] = [];
  for (const key of FORBIDDEN_KEYS) {
    if (key in manifest) {
      found.push({ file: relative(process.cwd(), absPath), key });
    }
  }
  return found;
}

async function main(): Promise<number> {
  const { values } = parseArgs({
    args: process.argv.slice(2),
    options: {
      root: { type: "string" },
      json: { type: "boolean", default: false },
    },
    strict: true,
  });

  const rootDir = resolve(values.root ?? process.cwd());
  const manifests = await resolveWorkspaceManifests(rootDir);
  const violations: Violation[] = [];
  for (const m of manifests) {
    violations.push(...(await checkManifest(m)));
  }

  if (values.json) {
    const out: JsonOutput = { violations };
    process.stdout.write(JSON.stringify(out));
  } else if (violations.length === 0) {
    process.stdout.write(`check-no-resolutions: scanned ${manifests.length} package.json files, 0 violations\n`);
  } else {
    process.stdout.write(`check-no-resolutions: ${violations.length} violation(s)\n`);
    for (const v of violations) {
      process.stdout.write(`  ${v.file}: forbidden key "${v.key}"\n`);
    }
  }

  return violations.length === 0 ? 0 : 1;
}

process.exit(await main());
