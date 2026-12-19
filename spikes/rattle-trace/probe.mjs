import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { runCommand, tracedEnv } from "./runner.mjs";

const args = process.argv.slice(2);
const get = (flag, def) => {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : def;
};
const root = path.resolve(get("--root"));
const pairs = JSON.parse(fs.readFileSync(get("--pairs"), "utf8"));
const outFile = path.resolve(get("--out"));
const vitest = get("--vitest", "node_modules/.bin/vitest");
const vflags = get("--vflags", "--maxWorkers=2");
const klass = get("--class", "b");
const git = (...a) => execFileSync("git", a, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 }).trim();
const traceFile = path.join("/tmp", `probe-${process.pid}.jsonl`);

async function run(test, probed) {
  fs.rmSync(traceFile, { force: true });
  const res = await runCommand(root, `${vitest} run ${vflags} ${test}`, tracedEnv(traceFile, root));
  const text = res.output.replace(/\x1b\[[0-9;]*m/g, "");
  const m = /Tests\s+(.*)/.exec(text);
  const readProbe = probed ? fs.existsSync(traceFile) && fs.readFileSync(traceFile, "utf8").includes(path.join(root, probed)) : null;
  return { exit: res.code, summary: m ? m[1].trim() : null, probeThrown: text.includes("soll-rattle probe"), traceReadsFile: readProbe, ms: Math.round(res.ms) };
}

const byCommit = new Map();
for (const c of pairs.commits) for (const p of c.pairs) if (p.class === klass) byCommit.set(c.commit, [...(byCommit.get(c.commit) ?? []), p]);
const out = fs.existsSync(outFile) ? JSON.parse(fs.readFileSync(outFile, "utf8")) : { pairs: [] };
const done = new Set(out.pairs.map((x) => x.commit + " " + x.test));
for (const [commit, all] of byCommit) {
  const ps = all.filter((p) => !done.has(commit + " " + p.test));
  if (!ps.length) continue;
  const parent = git("rev-parse", commit + "^");
  git("checkout", "-q", "-f", "--detach", parent);
  const atParent = new Map();
  for (const p of ps) atParent.set(p.test, await run(p.test));
  git("checkout", "-q", "-f", "--detach", commit);
  for (const p of ps) {
    const atCommit = await run(p.test);
    const probes = [];
    for (const f of p.inClosure) {
      const abs = path.join(root, f);
      const orig = fs.readFileSync(abs, "utf8");
      fs.writeFileSync(abs, 'throw new Error("soll-rattle probe");\n' + orig);
      const r = await run(p.test, f);
      fs.writeFileSync(abs, orig);
      probes.push({ file: f, ...r, fails: r.exit !== 0 });
    }
    git("checkout", "-q", "-f", commit);
    const par = atParent.get(p.test);
    out.pairs.push({
      commit,
      test: p.test,
      class: klass,
      atParent: par,
      atCommit,
      realMiss: par.exit === 0 && atCommit.exit !== 0,
      probes,
      probeFails: probes.some((x) => x.fails),
    });
    fs.writeFileSync(outFile, JSON.stringify(out, null, 2));
    console.error(commit.slice(0, 9), p.test.split("/").pop(), "parent", par.exit, "commit", atCommit.exit, probes.map((x) => x.fails).join(","));
  }
}
fs.rmSync(traceFile, { force: true });
