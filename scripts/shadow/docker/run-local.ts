#!/usr/bin/env bun
/**
 * Local red-CI backtest orchestrator (Docker) — infra/glue (no testable logic;
 * a thin Docker CLI wrapper, excluded from unit-test TDD like entrypoint.sh).
 *
 * Builds the soll-redci image, then launches N shard containers in parallel,
 * each reproducing its slice of the mined red-CI candidates against a seed repo
 * (default host clone /tmp/trpc-shadow, which carries refs/red/* for every mined
 * sha). Per-shard ChangeRecord[] land in --out; the script merges them and prints
 * records / sound / reproduced(flips>0) / UNSOUND. Local-Docker counterpart to
 * .github/workflows/red-ci-backtest.yml (same driver, same Linux fidelity).
 *
 * COLIMA/Docker-Desktop note: the VM only bind-mounts certain host paths
 * (colima mounts $HOME, NOT /tmp). --seed, --candidates and --out must all live
 * under a VM-mounted path (defaults are under ~/.cache/soll-redci). A bind mount
 * whose host source isn't visible in the VM silently becomes an empty dir.
 *
 * Usage:
 *   bun scripts/shadow/docker/run-local.ts [--shards N] [--repo trpc]
 *     [--candidates <host.json>] [--seed /tmp/trpc-shadow] [--out /tmp/red-ci-out]
 *     [--image soll-redci] [--no-build]
 */
import { spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { resolve } from "node:path";

function arg(name: string, def?: string): string | undefined {
  const i = process.argv.indexOf(`--${name}`);
  if (i === -1) return def;
  const v = process.argv[i + 1];
  return v && !v.startsWith("--") ? v : "true";
}

const shards = Number(arg("shards", "4"));
const repo = arg("repo", "trpc")!;
const seed = resolve(arg("seed", `${process.env.HOME}/.cache/soll-redci/trpc-seed.git`)!);
const outDir = resolve(arg("out", `${process.env.HOME}/.cache/soll-redci/out`)!);
const image = arg("image", "soll-redci")!;
const candidates = arg("candidates");
const noBuild = arg("no-build") === "true";

const dockerCfg = "/tmp/soll-dockercfg";
mkdirSync(dockerCfg, { recursive: true });
if (!existsSync(`${dockerCfg}/config.json`)) writeFileSync(`${dockerCfg}/config.json`, "{}\n");
// Preserve CLI plugins (buildx/compose) that a synthetic DOCKER_CONFIG would hide.
mkdirSync(`${dockerCfg}/cli-plugins`, { recursive: true });
for (const p of ["docker-buildx", "docker-compose"]) {
  for (const cand of [
    `${process.env.HOME}/.docker/cli-plugins/${p}`,
    `/opt/homebrew/lib/docker/cli-plugins/${p}`,
    `/opt/homebrew/bin/${p}`,
  ]) {
    if (existsSync(cand) && !existsSync(`${dockerCfg}/cli-plugins/${p}`)) {
      try {
        symlinkSync(cand, `${dockerCfg}/cli-plugins/${p}`);
      } catch {}
      break;
    }
  }
}
const env = {
  ...process.env,
  DOCKER_CONFIG: process.env.DOCKER_CONFIG ?? dockerCfg,
  DOCKER_BUILDKIT: "1",
};

function docker(dargs: string[], capture = false) {
  return spawnSync("docker", dargs, {
    env,
    stdio: capture ? ["ignore", "pipe", "pipe"] : "inherit",
    encoding: "utf8",
  });
}

if (!existsSync(seed)) {
  console.error(
    `seed repo not found: ${seed} (clone the target there, with refs/red/* for mined shas)`,
  );
  process.exit(1);
}
mkdirSync(outDir, { recursive: true });

if (!noBuild) {
  console.error(`[build] soll-redci image (builds soll for Linux; first run is slow)...`);
  const b = docker(["build", "-f", "scripts/shadow/docker/Dockerfile", "-t", image, "."]);
  if (b.status !== 0) process.exit(b.status ?? 1);
}

const names: string[] = [];
for (let s = 0; s < shards; s++) {
  const name = `redci-${repo}-${s}`;
  docker(["rm", "-f", name], true);
  const run = [
    "run",
    "-d",
    "--name",
    name,
    "-v",
    `${seed}:/trpc-src:ro`,
    "-v",
    `${outDir}:/out`,
    "-e",
    `REPO=${repo}`,
  ];
  if (candidates)
    run.push("-v", `${resolve(candidates)}:/cand.json:ro`, "-e", "CANDIDATES=/cand.json");
  run.push(image, String(s), String(shards));
  const r = docker(run, true);
  if (r.status !== 0) console.error(`[shard ${s}] start failed: ${r.stderr}`);
  else {
    names.push(name);
    console.error(`[shard ${s}] started (${name})`);
  }
}

for (const name of names) docker(["wait", name], true);
for (const name of names) {
  const logs = docker(["logs", name], true);
  const lines = ((logs.stdout ?? "") + (logs.stderr ?? ""))
    .split("\n")
    .filter((l) => /RESULT|OK |SKIP /.test(l));
  console.error(`\n-- ${name} --\n${lines.slice(-14).join("\n")}`);
}

const files = readdirSync(outDir).filter((f) => /red-out-\d+\.json$/.test(f));
const recs: Array<{ changeId: string; sound: boolean; flips: string[]; misses: string[] }> = [];
for (const f of files) recs.push(...JSON.parse(readFileSync(`${outDir}/${f}`, "utf8")));
const reproduced = recs.filter((r) => r.flips.length > 0);
const unsound = recs.filter((r) => !r.sound);
writeFileSync(`${outDir}/merged.json`, JSON.stringify(recs, null, 2) + "\n");
console.error(
  `\n=== MERGED: records=${recs.length} sound=${recs.filter((r) => r.sound).length}/${recs.length} reproduced(flips>0)=${reproduced.length} ===`,
);
console.error(`reproduced: ${JSON.stringify(reproduced.map((r) => r.changeId))}`);
console.error(
  `UNSOUND: ${JSON.stringify(unsound.map((r) => ({ id: r.changeId, misses: r.misses })))}`,
);
console.error(`merged -> ${outDir}/merged.json`);
