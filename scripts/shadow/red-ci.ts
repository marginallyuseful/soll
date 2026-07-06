/**
 * Red-CI backtest driver (Linux/CI).
 *
 * Reproduces mined red-CI builds (docs/validation/red-ci/<repo>-candidates.json)
 * as soundness probes: for each failed-CI commit, run the suite at base and head,
 * compute the flip set, run soll over the diff, and check soll selected the
 * newly-failing test files. Reuses the shadow harness's replayChange for
 * parse/flip/select/compare; only the git-fetch + install recipe differs.
 *
 * WHY Linux-only: trpc's CI runs on ubuntu. On macOS the full suite fails at both
 * base and head for environment reasons (e.g. OpenSSL/ALPN in http2 tests), so no
 * status *change* is observable — no flip. Faithful reproduction needs the CI OS.
 *
 * Dependency-bump probes REQUIRE --frozen-lockfile: a non-frozen install
 * re-resolves versions and installs something other than the commit pinned,
 * masking the very regression under test.
 *
 * Invoked by .github/workflows/red-ci-backtest.yml (matrix over shards).
 */

import { spawnSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { replayChange } from "./replay.ts";
import { REPOS } from "./repos.ts";

/**
 * Partition candidate ids into a shard for parallel CI matrix execution.
 *
 * Round-robin (stride = total) so each shard samples the full date range rather
 * than a contiguous time block: candidate i belongs to shard (i % total). This
 * keeps per-shard wall time balanced. Every candidate lands in exactly one shard;
 * shards are disjoint; input order is preserved.
 */
export function shardCandidates(ids: string[], index: number, total: number): string[] {
  const out: string[] = [];
  for (let i = index; i < ids.length; i += total) {
    out.push(ids[i]);
  }
  return out;
}

/** Shape of docs/validation/red-ci/<repo>-candidates.json. */
interface RedCandidateFile {
  repo: string;
  candidates: Array<{ sha: string; changeId: string; createdAt: string }>;
}

function git(repoRoot: string, args: string[]): { ok: boolean; out: string } {
  const r = spawnSync("git", ["-C", repoRoot, ...args], { encoding: "utf8" });
  return { ok: r.status === 0, out: (r.stdout ?? "").trim() };
}

/**
 * Resolve the base ref for a red commit. Prefer the merge-base with the repo's
 * main line (captures the full PR diff for unmerged heads); for commits already
 * on main (merge-base === sha) use the first parent. Returns null if unresolved.
 */
function resolveBase(repoRoot: string, sha: string, mainRef: string): string | null {
  const mb = git(repoRoot, ["merge-base", mainRef, sha]);
  if (mb.ok && mb.out && mb.out !== sha) return mb.out;
  const parent = git(repoRoot, ["rev-parse", `${sha}^`]);
  return parent.ok && parent.out ? parent.out : null;
}

/**
 * Suite runner for red-CI reproduction: FROZEN install (exact pinned deps, so a
 * dependency bump actually installs the bumped version) + vitest → junit.
 */
function runSuite(cwd: string): { report: string } {
  const cmd =
    "corepack pnpm install --frozen-lockfile --prefer-offline > /dev/null 2>&1 && " +
    "corepack pnpm exec vitest run --reporter=junit --outputFile=shadow-report.xml";
  spawnSync("sh", ["-c", cmd], { cwd, stdio: ["ignore", "pipe", "pipe"], timeout: 900_000 });
  return { report: readFileSync(join(cwd, "shadow-report.xml"), "utf8") };
}

/**
 * Main entry: reproduce a shard of a repo's mined red-CI builds.
 *
 * argv: <repoName> <repoRoot> <candidatesFile> <shardIndex> <shardTotal> <outFile>
 *       <quarantineFile> <mainRef>
 * Writes ChangeRecord[] (incrementally) to outFile and a .skipped.json sidecar.
 */
async function main(): Promise<void> {
  const [repoName, repoRoot, candFile, idxS, totS, outFile, quarFile, mainRef] =
    process.argv.slice(2);
  const repo = REPOS.find((r) => r.name === repoName);
  if (!repo) throw new Error(`unknown repo ${repoName}`);
  const quarantine: string[] = quarFile ? JSON.parse(readFileSync(quarFile, "utf8")) : [];
  const data = JSON.parse(readFileSync(candFile, "utf8")) as RedCandidateFile;
  const shas = shardCandidates(
    data.candidates.map((c) => c.sha),
    Number(idxS),
    Number(totS),
  );

  const records: Array<{ changeId: string; source: string; sound: boolean; flips: string[] }> = [];
  const skipped: Array<{ sha: string; reason: string }> = [];
  for (const sha of shas) {
    try {
      if (!git(repoRoot, ["cat-file", "-e", `${sha}^{commit}`]).ok) {
        git(repoRoot, ["fetch", "--no-tags", "--quiet", "origin", sha]);
      }
      const base = resolveBase(repoRoot, sha, mainRef ?? "origin/main");
      if (!base) {
        skipped.push({ sha, reason: "no base" });
        continue;
      }
      const rec = await replayChange(repo, repoRoot, base, sha, {
        runSuite: (cwd: string) => runSuite(cwd),
        quarantine,
      });
      rec.changeId = sha.slice(0, 10);
      rec.source = "red-ci";
      records.push(rec);
      writeFileSync(outFile, JSON.stringify(records, null, 2) + "\n");
      process.stderr.write(
        `OK   ${sha.slice(0, 10)} sound=${rec.sound} flips=${rec.flips.length}\n`,
      );
    } catch (e) {
      skipped.push({ sha, reason: (e as Error).message.split("\n")[0] });
      process.stderr.write(`SKIP ${sha.slice(0, 10)} :: ${(e as Error).message.split("\n")[0]}\n`);
    }
  }
  writeFileSync(outFile, JSON.stringify(records, null, 2) + "\n");
  writeFileSync(
    outFile.replace(/\.json$/, ".skipped.json"),
    JSON.stringify(skipped, null, 2) + "\n",
  );
  const reproduced = records.filter((r) => r.flips.length > 0).length;
  process.stderr.write(
    `RESULT shard ${idxS}/${totS}: records=${records.length} reproduced(flips>0)=${reproduced} skipped=${skipped.length}\n`,
  );
}

if (import.meta.main) {
  main().catch((e) => {
    process.stderr.write(`fatal: ${(e as Error).message}\n`);
    process.exit(1);
  });
}
