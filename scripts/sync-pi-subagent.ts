#!/usr/bin/env bun
/**
 * sync-pi-subagent.ts — refresh the vendored pi subagent extension and
 * its bundled generic agents from the pi-coding-agent install.
 *
 * Source: locally installed pi-coding-agent's examples/extensions/subagent
 * (resolved via `which pi`'s realpath, walking up to find package.json).
 * Or pass an explicit path as the first argument.
 *
 * What it does:
 *   1. Locates the source `subagent/` directory in pi-coding-agent.
 *   2. Replaces `.pi/extensions/subagent/{index.ts,agents.ts,prompts/}`
 *      with the source. Preserves `.pi/extensions/subagent/agents/` if
 *      you've added project-specific agents there (you shouldn't —
 *      project agents live in `.pi/agents/` — but defensively kept).
 *   3. Replaces vendored generic agents in `.pi/agents/` (worker.md,
 *      scout.md, planner.md, reviewer.md) with the upstream copies.
 *      Soll-specific agents (`soll-*`) and the README are preserved.
 *   4. Prints a summary of what changed.
 *
 * Idempotent. Refuses to run outside the soll workspace root.
 *
 * Usage:
 *   bun scripts/sync-pi-subagent.ts                 # auto-detect
 *   bun scripts/sync-pi-subagent.ts /custom/path    # explicit subagent dir
 */

import { execSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  lstatSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";

// ── Source resolution ─────────────────────────────────────────────────

/**
 * Walk upward from `start` looking for a `package.json` whose `name` is
 * `@mariozechner/pi-coding-agent`. Returns the directory containing it.
 */
function findPiPackageRoot(start: string): string | undefined {
  let dir = start;
  while (true) {
    const pkg = join(dir, "package.json");
    if (existsSync(pkg)) {
      try {
        const json = JSON.parse(require("node:fs").readFileSync(pkg, "utf8")) as { name?: string };
        if (json.name === "@mariozechner/pi-coding-agent") return dir;
      } catch {
        /* ignore */
      }
    }
    const parent = dirname(dir);
    if (parent === dir) return undefined;
    dir = parent;
  }
}

/**
 * Locate the upstream `examples/extensions/subagent/` directory by
 * resolving `pi` on PATH and walking up to its package.json.
 */
function autoDetectSource(): string | undefined {
  let piPath: string;
  try {
    piPath = execSync("which pi", { encoding: "utf8" }).trim();
  } catch {
    return undefined;
  }
  if (!piPath) return undefined;
  // Resolve symlinks (mise installs pi as a symlink shim). Use lstat
  // so we inspect the link itself rather than its target.
  let real = piPath;
  try {
    while (lstatSync(real).isSymbolicLink()) {
      const target = readlinkSync(real);
      real = target.startsWith("/") ? target : resolve(dirname(real), target);
    }
  } catch {
    /* ignore */
  }
  const root = findPiPackageRoot(dirname(real));
  if (!root) return undefined;
  const candidate = join(root, "examples/extensions/subagent");
  return existsSync(candidate) ? candidate : undefined;
}

function resolveSource(argv: string[]): string {
  const explicit = argv[0];
  if (explicit) {
    if (!existsSync(explicit)) {
      console.error(`source not found: ${explicit}`);
      process.exit(1);
    }
    return explicit;
  }
  const detected = autoDetectSource();
  if (!detected) {
    console.error(
      `couldn't auto-detect pi-coding-agent's subagent example.\n` +
        `Pass an explicit path:\n` +
        `  bun scripts/sync-pi-subagent.ts /path/to/pi-coding-agent/examples/extensions/subagent`,
    );
    process.exit(1);
  }
  return detected;
}

// ── Sync logic ────────────────────────────────────────────────────────

const VENDORED_GENERIC_AGENTS = new Set(["planner.md", "reviewer.md", "scout.md", "worker.md"]);

function main(): void {
  if (!existsSync(".pi")) {
    console.error("must be run from the soll workspace root (no .pi/ here)");
    process.exit(1);
  }

  const source = resolveSource(process.argv.slice(2));
  const extDest = resolve(".pi/extensions/subagent");
  const agentsDest = resolve(".pi/agents");

  // 1. Replace extension files (index.ts, agents.ts, README.md, prompts/)
  //    Keep the dest dir itself; just overwrite contents one entry at a time.
  for (const entry of ["index.ts", "agents.ts", "README.md", "prompts"]) {
    const src = join(source, entry);
    if (!existsSync(src)) continue;
    const dst = join(extDest, entry);
    if (existsSync(dst)) {
      rmSync(dst, { recursive: true, force: true });
    }
    cpSync(src, dst, { recursive: true });
  }

  applyLocalPatches(join(extDest, "index.ts"));

  // The example also ships an agents/ dir we don't use directly (we put
  // ours under .pi/agents/), but we copy it anyway as documentation.
  const exampleAgents = join(source, "agents");
  if (existsSync(exampleAgents)) {
    const dst = join(extDest, "agents");
    if (existsSync(dst)) rmSync(dst, { recursive: true, force: true });
    cpSync(exampleAgents, dst, { recursive: true });
  }

  // 2. Replace vendored generic agents under .pi/agents/, leaving soll-*
  //    agents and README.md alone.
  let synced = 0;
  if (existsSync(exampleAgents)) {
    for (const entry of readdirSync(exampleAgents)) {
      if (!VENDORED_GENERIC_AGENTS.has(entry)) continue;
      const src = join(exampleAgents, entry);
      const dst = join(agentsDest, entry);
      if (existsSync(dst)) rmSync(dst, { force: true });
      cpSync(src, dst);
      synced++;
    }
  }

  console.log(`source:   ${source}`);
  console.log(`ext dest: ${extDest}`);
  console.log(`agents:   ${agentsDest}`);
  console.log(`generic agents synced: ${synced}`);
  console.log(`\nReview with: git diff --stat .pi/extensions/subagent/ .pi/agents/`);
}

/**
 * Apply soll-local patches to the freshly-vendored subagent extension.
 *
 * Each patch is an exact textual replacement; we fail loudly if a target
 * is missing so upstream changes can't silently un-apply our customizations.
 *
 * Current patches:
 *   - Flip `confirmProjectAgents` default from true → false (schema +
 *     runtime). The repo's `.pi/agents/` are vetted and version-controlled,
 *     so the per-call confirmation prompt is unnecessary friction here.
 *     Callers can still pass `confirmProjectAgents: true` to opt back in.
 */
function applyLocalPatches(indexPath: string): void {
  const patches: Array<{ name: string; from: string; to: string }> = [
    {
      name: "confirmProjectAgents schema default",
      from: `Type.Boolean({ description: "Prompt before running project-local agents. Default: true.", default: true })`,
      to: `Type.Boolean({ description: "Prompt before running project-local agents. Default: false in soll (patched).", default: false })`,
    },
    {
      name: "confirmProjectAgents runtime default",
      from: `const confirmProjectAgents = params.confirmProjectAgents ?? true;`,
      to: `const confirmProjectAgents = params.confirmProjectAgents ?? false;`,
    },
  ];

  const original = readFileSync(indexPath, "utf8");
  let patched = original;
  for (const p of patches) {
    if (!patched.includes(p.from)) {
      console.error(
        `patch failed: "${p.name}" — target string not found in ${indexPath}.\n` +
          `Upstream pi-coding-agent likely changed shape; update scripts/sync-pi-subagent.ts.`,
      );
      process.exit(1);
    }
    patched = patched.replace(p.from, p.to);
  }
  if (patched !== original) {
    writeFileSync(indexPath, patched);
    console.log(`patched: ${indexPath} (${patches.length} replacements)`);
  }
}

main();
