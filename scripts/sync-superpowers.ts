#!/usr/bin/env bun
/**
 * sync-superpowers.ts — refresh the vendored superpowers skill snapshot.
 *
 * Source: latest installed version of the superpowers plugin under
 *   ~/.claude/plugins/cache/claude-plugins-official/superpowers/<version>/skills/
 * (or an explicit path passed as the first argument).
 *
 * Destination: .pi/skills/superpowers/ in the soll repo.
 *
 * What it does:
 *   1. Locates the source `skills/` directory.
 *   2. Removes everything under .pi/skills/superpowers/ EXCEPT README.md.
 *   3. Copies the source skill subdirs into place.
 *   4. Prints a summary of what changed (added / updated / removed skills).
 *
 * Idempotent. Safe to run repeatedly. Exits non-zero if no source can be
 * found or the destination is outside the soll workspace.
 *
 * Usage:
 *   bun scripts/sync-superpowers.ts                 # auto-detect latest
 *   bun scripts/sync-superpowers.ts /custom/path    # explicit source
 */

import { cpSync, existsSync, mkdirSync, readdirSync, rmSync, statSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

// ── Locate source ──────────────────────────────────────────────────────

/**
 * Default plugin cache root. Versions live in subdirectories named by
 * semver string (e.g. `5.0.7/`).
 */
const DEFAULT_CACHE_ROOT = join(
  homedir(),
  ".claude/plugins/cache/claude-plugins-official/superpowers",
);

/**
 * Pick the highest-numbered version directory under the cache root.
 * Falls back to the most recently modified directory if version parsing
 * fails. Returns undefined if the cache root doesn't exist.
 */
function findLatestVersion(cacheRoot: string): string | undefined {
  if (!existsSync(cacheRoot)) return undefined;
  const entries = readdirSync(cacheRoot)
    .map((name) => ({ name, full: join(cacheRoot, name) }))
    .filter(({ full }) => statSync(full).isDirectory());
  if (entries.length === 0) return undefined;

  // Try semver-like sort first (numeric major.minor.patch).
  const semverSorted = entries
    .map((e) => ({
      ...e,
      parts: e.name.split(".").map((p) => Number.parseInt(p, 10)),
    }))
    .filter((e) => e.parts.every((n) => Number.isFinite(n)))
    .sort((a, b) => {
      for (let i = 0; i < Math.max(a.parts.length, b.parts.length); i++) {
        const diff = (b.parts[i] ?? 0) - (a.parts[i] ?? 0);
        if (diff !== 0) return diff;
      }
      return 0;
    });
  if (semverSorted.length > 0) return semverSorted[0].full;

  // Fallback: most recently modified directory.
  return entries.sort((a, b) => statSync(b.full).mtimeMs - statSync(a.full).mtimeMs)[0].full;
}

function resolveSource(argv: string[]): string {
  const explicit = argv[0];
  if (explicit) {
    const skills = explicit.endsWith("/skills") ? explicit : join(explicit, "skills");
    if (!existsSync(skills)) {
      console.error(`source not found: ${skills}`);
      process.exit(1);
    }
    return skills;
  }
  const versionDir = findLatestVersion(DEFAULT_CACHE_ROOT);
  if (!versionDir) {
    console.error(
      `superpowers plugin cache not found at ${DEFAULT_CACHE_ROOT}\n` +
        `Install the plugin (or pass an explicit path):\n` +
        `  bun scripts/sync-superpowers.ts /path/to/superpowers/skills`,
    );
    process.exit(1);
  }
  const skillsDir = join(versionDir, "skills");
  if (!existsSync(skillsDir)) {
    console.error(`expected skills/ subdir not found in ${versionDir}`);
    process.exit(1);
  }
  return skillsDir;
}

// ── Sync ───────────────────────────────────────────────────────────────

/**
 * List skill names (subdirectories containing a SKILL.md) under a path.
 * Names are sorted alphabetically.
 */
function listSkills(dir: string): string[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter((name) => {
      const full = join(dir, name);
      try {
        return statSync(full).isDirectory() && existsSync(join(full, "SKILL.md"));
      } catch {
        return false;
      }
    })
    .sort();
}

function main(): void {
  const source = resolveSource(process.argv.slice(2));
  const dest = resolve(".pi/skills/superpowers");
  if (!resolve(".").startsWith(resolve(".") /* tautology guard */)) {
    /* unreachable, kept for clarity */
  }
  if (!existsSync(".pi")) {
    console.error("must be run from the soll workspace root (no .pi/ here)");
    process.exit(1);
  }

  const before = listSkills(dest);
  const incoming = listSkills(source);

  // Wipe everything except README.md so we don't leave stale skill dirs
  // when the upstream removes one.
  if (existsSync(dest)) {
    for (const entry of readdirSync(dest)) {
      if (entry === "README.md") continue;
      rmSync(join(dest, entry), { recursive: true, force: true });
    }
  } else {
    mkdirSync(dest, { recursive: true });
  }

  // Copy each incoming skill subdir.
  for (const skill of incoming) {
    cpSync(join(source, skill), join(dest, skill), { recursive: true });
  }

  const beforeSet = new Set(before);
  const incomingSet = new Set(incoming);
  const added = incoming.filter((s) => !beforeSet.has(s));
  const removed = before.filter((s) => !incomingSet.has(s));
  const kept = incoming.filter((s) => beforeSet.has(s));

  console.log(`source:  ${source}`);
  console.log(`dest:    ${dest}`);
  console.log(`skills:  ${incoming.length} total`);
  if (added.length > 0) console.log(`added:   ${added.join(", ")}`);
  if (removed.length > 0) console.log(`removed: ${removed.join(", ")}`);
  if (kept.length > 0) console.log(`updated: ${kept.length} (content may differ; check git diff)`);
  console.log(`\nReview with: git diff --stat .pi/skills/superpowers/`);
}

main();
