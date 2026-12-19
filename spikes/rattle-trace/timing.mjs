import { execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const args = process.argv.slice(2);
const get = (flag, def) => {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : def;
};
const root = path.resolve(get("--root"));
const sollMain = path.resolve(get("--main"));
const sollFix = path.resolve(get("--fix"));
const commits = get("--commits").split(",");
const runs = Number(get("--runs", "3"));
const outFile = path.resolve(get("--out"));
const git = (...a) => execFileSync("git", a, { cwd: root, encoding: "utf8" }).trim();

const out = { runs, commits: [] };
for (const c of commits) {
  const full = git("rev-parse", c);
  const parent = git("rev-parse", full + "^");
  git("checkout", "-q", "-f", "--detach", full);
  const rec = { commit: full, main: [], fix: [], selected: {} };
  for (let i = 0; i < runs; i++) {
    for (const [name, bin] of [["main", sollMain], ["fix", sollFix]]) {
      const t0 = process.hrtime.bigint();
      const r = spawnSync(bin, ["affected", "--base", parent], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
      const ms = Number(process.hrtime.bigint() - t0) / 1e6;
      rec[name].push(Math.round(ms));
      if (i === 0) {
        const j = JSON.parse(r.stdout);
        rec.selected[name] = j.data.files.map((x) => (typeof x === "string" ? x : x.path)).filter((f) => /\.test\.tsx?$/.test(f)).length;
      }
    }
  }
  out.commits.push(rec);
  console.error(full.slice(0, 9), rec.main.join("/"), rec.fix.join("/"));
}
fs.writeFileSync(outFile, JSON.stringify(out, null, 2));
