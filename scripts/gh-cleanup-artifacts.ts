#!/usr/bin/env bun
/**
 * Delete GitHub Actions artifacts for a repo, filtered by name pattern and/or
 * minimum age. Used to reclaim Actions storage quota consumed by build
 * artifacts that outlive their usefulness (e.g. intra-run binaries that are
 * downloaded by a later job in the same workflow run and never needed again).
 *
 * Auth: uses `gh auth token` for the currently active gh CLI account, so run
 * `gh auth switch` first if the account tied to this repo differs from the
 * default.
 *
 * Usage:
 *   bun scripts/gh-cleanup-artifacts.ts --repo <owner/repo> [options]
 *
 * Options:
 *   --repo <owner/repo>   Required. Target repository.
 *   --name <glob>         Only delete artifacts whose name matches this glob
 *                         (supports simple `*` wildcards). Can be repeated.
 *   --older-than <dur>    Only delete artifacts created before now - <dur>.
 *                         Duration like "1h", "30m", "2d". Default: 0 (any age).
 *   --dry-run             List what would be deleted without deleting.
 *   --concurrency N       Parallel delete requests (default: 8).
 *
 * Examples:
 *   bun scripts/gh-cleanup-artifacts.ts --repo marginallyuseful/soll \
 *     --name "soll-*" --name "napi-*" --dry-run
 *
 *   bun scripts/gh-cleanup-artifacts.ts --repo marginallyuseful/soll \
 *     --name "soll-*" --name "napi-*" --older-than 1h
 *
 * Prints progress to stderr and a summary ("[deleted/matched] of <total>
 * artifacts, freed ~<size>") to stdout at the end.
 */

import { parseArgs } from "util";
import { $ } from "bun";

const { values } = parseArgs({
  args: Bun.argv.slice(2),
  options: {
    repo: { type: "string" },
    name: { type: "string", multiple: true },
    "older-than": { type: "string" },
    "dry-run": { type: "boolean", default: false },
    concurrency: { type: "string", default: "8" },
  },
  allowPositionals: false,
});

if (!values.repo) {
  console.error("Error: --repo <owner/repo> is required");
  process.exit(1);
}

const [owner, repo] = values.repo.split("/");
if (!owner || !repo) {
  console.error(`Error: --repo must be "owner/repo", got: ${values.repo}`);
  process.exit(1);
}

function globToRegExp(glob: string): RegExp {
  const escaped = glob.replace(/[.+^${}()|[\]\\]/g, "\\$&").replace(/\*/g, ".*");
  return new RegExp(`^${escaped}$`);
}

const namePatterns = (values.name ?? []).map(globToRegExp);

function parseDuration(input: string | undefined): number {
  if (!input) return 0;
  const match = input.match(/^(\d+)([smhd])$/);
  if (!match) {
    console.error(`Error: --older-than must look like "30m", "2h", "1d" — got: ${input}`);
    process.exit(1);
  }
  const [, amountStr, unit] = match;
  const amount = Number(amountStr);
  const unitMs: Record<string, number> = { s: 1000, m: 60_000, h: 3_600_000, d: 86_400_000 };
  return amount * unitMs[unit];
}

const olderThanMs = parseDuration(values["older-than"]);
const cutoff = Date.now() - olderThanMs;
const concurrency = Math.max(1, Number(values.concurrency) || 8);

const token = (await $`gh auth token`.text()).trim();

interface Artifact {
  id: number;
  name: string;
  size_in_bytes: number;
  created_at: string;
}

async function listArtifacts(): Promise<Artifact[]> {
  const artifacts: Artifact[] = [];
  let page = 1;
  for (;;) {
    const res = await fetch(
      `https://api.github.com/repos/${owner}/${repo}/actions/artifacts?per_page=100&page=${page}`,
      { headers: { Authorization: `Bearer ${token}`, Accept: "application/vnd.github+json" } },
    );
    if (!res.ok) {
      throw new Error(`List artifacts failed: ${res.status} ${await res.text()}`);
    }
    const data = (await res.json()) as { artifacts: Artifact[] };
    if (data.artifacts.length === 0) break;
    artifacts.push(...data.artifacts);
    page += 1;
  }
  return artifacts;
}

async function deleteArtifact(id: number): Promise<void> {
  const res = await fetch(`https://api.github.com/repos/${owner}/${repo}/actions/artifacts/${id}`, {
    method: "DELETE",
    headers: { Authorization: `Bearer ${token}`, Accept: "application/vnd.github+json" },
  });
  if (!res.ok && res.status !== 404) {
    throw new Error(`Delete artifact ${id} failed: ${res.status} ${await res.text()}`);
  }
}

const all = await listArtifacts();
const matched = all.filter((a) => {
  const nameOk = namePatterns.length === 0 || namePatterns.some((re) => re.test(a.name));
  const ageOk = new Date(a.created_at).getTime() <= cutoff;
  return nameOk && ageOk;
});

const totalBytes = matched.reduce((sum, a) => sum + a.size_in_bytes, 0);
const gb = (totalBytes / 1024 ** 3).toFixed(3);

console.error(
  `Matched ${matched.length} of ${all.length} artifacts (~${gb} GB)${values["dry-run"] ? " [dry run]" : ""}`,
);

if (values["dry-run"]) {
  for (const a of matched.slice(0, 20)) {
    console.error(
      `  would delete: ${a.name} (${(a.size_in_bytes / 1024 / 1024).toFixed(1)} MB, ${a.created_at})`,
    );
  }
  if (matched.length > 20) console.error(`  ... and ${matched.length - 20} more`);
  console.log(`[dry-run] ${matched.length} of ${all.length} artifacts, would free ~${gb} GB`);
  process.exit(0);
}

let done = 0;
let failed = 0;
const queue = [...matched];

async function worker(): Promise<void> {
  for (;;) {
    const artifact = queue.shift();
    if (!artifact) return;
    try {
      await deleteArtifact(artifact.id);
      done += 1;
    } catch (e) {
      failed += 1;
      console.error(`  failed: ${artifact.name}#${artifact.id}: ${(e as Error).message}`);
    }
    if ((done + failed) % 100 === 0) {
      console.error(`  progress: ${done + failed}/${matched.length}`);
    }
  }
}

await Promise.all(Array.from({ length: concurrency }, () => worker()));

console.log(
  `[${done}/${matched.length}] deleted (${failed} failed) of ${all.length} total artifacts, freed ~${gb} GB`,
);
