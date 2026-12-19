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
const classify = JSON.parse(fs.readFileSync(get("--classify"), "utf8"));
const outFile = path.resolve(get("--out"));
const git = (...a) => execFileSync("git", a, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 }).trim();

function aliasMap() {
  const packagesDir = path.join(root, "packages");
  const aliases = {};
  const dirs = fs.readdirSync(packagesDir).filter((it) => it !== "tests" && !it.startsWith(".") && fs.existsSync(path.join(packagesDir, it, "package.json")));
  for (const pkg of dirs.sort()) {
    const json = JSON.parse(fs.readFileSync(path.join(packagesDir, pkg, "package.json"), "utf8"));
    for (const key of Object.keys(json.exports ?? {}).sort()) {
      if (key.includes(".json")) continue;
      aliases[`@trpc/${pkg}${key.slice(1)}`] = path.join("packages", pkg, "src", key.slice(1));
    }
  }
  return Object.entries(aliases).sort((a, b) => b[0].length - a[0].length);
}

function resolveFile(base) {
  for (const c of [base, base + ".ts", base + ".tsx", path.join(base, "index.ts"), path.join(base, "index.tsx")]) {
    if (fs.existsSync(path.join(root, c)) && fs.statSync(path.join(root, c)).isFile()) return c;
  }
  return null;
}

function walk(dir, out = []) {
  for (const e of fs.readdirSync(path.join(root, dir), { withFileTypes: true })) {
    if (e.name === "node_modules") continue;
    const p = path.join(dir, e.name);
    if (e.isDirectory()) walk(p, out);
    else if (/\.(ts|tsx)$/.test(e.name)) out.push(p);
  }
  return out;
}

function rewrite(scope, map) {
  let n = 0;
  for (const f of walk(scope)) {
    const src = fs.readFileSync(path.join(root, f), "utf8");
    const out = src.replace(/(from\s*|import\s*\(?\s*|import\s+)(["'])(@trpc\/[^"']+)\2/g, (m, pre, q, spec) => {
      for (const [k, v] of map) {
        if (spec === k || spec.startsWith(k + "/")) {
          const target = resolveFile(path.join(v, spec.slice(k.length)));
          if (!target) return m;
          let rel = path.relative(path.dirname(f), target).replace(/\.(tsx?)$/, "");
          if (!rel.startsWith(".")) rel = "./" + rel;
          n++;
          return `${pre}${q}${rel}${q}`;
        }
      }
      return m;
    });
    if (out !== src) fs.writeFileSync(path.join(root, f), out);
  }
  return n;
}

function affected(soll, changed) {
  const r = spawnSync(soll, ["affected", "--changed", changed.join(",")], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  const j = JSON.parse(r.stdout);
  return new Set(j.data.files.map((x) => (typeof x === "string" ? x : x.path)));
}

function closure(soll, test) {
  const r = spawnSync(soll, ["inspect", test], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  return new Set(JSON.parse(r.stdout).data.nodes.map((n) => n.path));
}

const out = { commits: [] };
for (const c of classify.commits) {
  const ds = c.misses.filter((m) => m.class === "d");
  if (!ds.length) continue;
  git("checkout", "-q", "-f", "--detach", c.commit);
  const changed = git("diff", "--name-only", c.commit + "^", c.commit).split("\n").filter(Boolean);
  const n = rewrite("packages/server/src", aliasMap());
  git("-c", "user.name=scratch", "-c", "user.email=scratch@example.invalid", "commit", "-q", "-a", "-m", "scratch", "--no-verify");
  const mainSet = affected(sollMain, changed);
  const fixSet = affected(sollFix, changed);
  const rec = { commit: c.commit, rewrittenSpecifiers: n, pairs: [] };
  for (const m of ds) {
    const clo = closure(sollFix, m.test);
    const inClosure = m.codeInputs.filter((f) => clo.has(f));
    let cls;
    if (!inClosure.length) cls = "d";
    else if (fixSet.has(m.test)) cls = mainSet.has(m.test) ? "selected-by-both" : "a";
    else cls = "b";
    rec.pairs.push({ test: m.test, codeInputs: m.codeInputs, inClosure, mainSelects: mainSet.has(m.test), fixSelects: fixSet.has(m.test), class: cls });
  }
  git("checkout", "-q", "-f", c.commit);
  out.commits.push(rec);
  fs.writeFileSync(outFile, JSON.stringify(out, null, 2));
  console.error(c.commit.slice(0, 9), n, rec.pairs.map((p) => p.class).join(","));
}
