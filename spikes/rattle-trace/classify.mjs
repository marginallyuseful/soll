import { execFileSync, spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import fs from "node:fs";
import path from "node:path";
import { selectTests } from "./audit.mjs";

const args = process.argv.slice(2);
const get = (flag, def) => {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : def;
};
const root = path.resolve(get("--root"));
const sollMain = path.resolve(get("--main"));
const sollFix = path.resolve(get("--fix"));
const numbers = JSON.parse(fs.readFileSync(get("--numbers"), "utf8"));
const outFile = path.resolve(get("--out"));
const scope = get("--scope", "packages/server");
const ts = createRequire(path.join(root, "package.json"))("typescript");

const CONFIGLIKE = /(^|\/)(vitest|vite|jest|tsconfig)[^/]*\.(ts|js|mjs|cjs|mts|json)$|setup/i;
const CODE = /\.(ts|tsx|js|jsx|mjs|cjs|mts|cts)$/;
const git = (...a) => execFileSync("git", a, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 }).trim();

function inspect(soll, test) {
  const r = spawnSync(soll, ["inspect", test], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  try {
    return JSON.parse(r.stdout).data;
  } catch {
    return null;
  }
}

const survivors = new Map();
function surviving(file) {
  if (survivors.has(file)) return survivors.get(file);
  let specs = null;
  try {
    const src = fs.readFileSync(path.join(root, file), "utf8");
    const out = ts.transpileModule(src, {
      fileName: file,
      compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ESNext, jsx: ts.JsxEmit.ReactJSX },
    }).outputText;
    specs = new Set();
    for (const m of out.matchAll(/(?:from\s*|import\s*\(?\s*|import\s+)["']([^"']+)["']/g)) specs.add(m[1]);
  } catch {}
  survivors.set(file, specs);
  return specs;
}

function reach(edges, test, target, keep) {
  const adj = new Map();
  for (const e of edges) {
    if (!keep(e)) continue;
    if (!adj.has(e.from)) adj.set(e.from, []);
    adj.get(e.from).push(e.to);
  }
  const seen = new Set([test]);
  const queue = [test];
  while (queue.length) {
    const n = queue.shift();
    if (n === target) return true;
    for (const m of adj.get(n) ?? []) if (!seen.has(m)) (seen.add(m), queue.push(m));
  }
  return false;
}

function nonCodeKind(p) {
  if (/(^|\/)package\.json$/.test(p)) return "package.json";
  if (/lock/.test(p) && !CODE.test(p)) return "lockfile";
  if (/(vitest|vite|jest|tsconfig)[^/]*$/.test(p)) return "config";
  if (/setup/i.test(p)) return "setup";
  if (!/\.[a-z0-9]+$/i.test(path.basename(p))) return "directory listing";
  return "other file";
}

const out = { commits: [] };
for (const c of numbers.commits) {
  if (!c.staticMisses.length && !c.staticOverSelections.length) continue;
  git("checkout", "-q", "--detach", c.commit);
  const tests = new Set(git("ls-files", `${scope}/**/*.test.ts`, `${scope}/**/*.test.tsx`).split("\n").filter(Boolean));
  const selMain = selectTests(sollMain, root, c.parent, tests);
  const selFix = selectTests(sollFix, root, c.parent, tests);
  const mainSet = new Set(selMain?.selected ?? []);
  const fixSet = new Set(selFix?.selected ?? []);
  const rec = {
    commit: c.commit,
    subject: c.subject,
    mainReproduced: JSON.stringify([...mainSet].sort()) === JSON.stringify([...c.sollSelected].sort()),
    fixSelected: [...fixSet].sort(),
    misses: [],
    over: [],
  };
  const inspFix = new Map();
  for (const m of c.staticMisses) {
    const test = m.test;
    const code = m.changedInputs.filter((f) => CODE.test(f) && !f.endsWith(".d.ts"));
    const nonCode = m.changedInputs.filter((f) => !code.includes(f));
    let insp = inspFix.get(test);
    if (!insp) inspFix.set(test, (insp = new Set((inspect(sollFix, test)?.nodes ?? []).map((n) => n.path))));
    const inClosure = code.filter((f) => insp.has(f));
    let cls;
    let detail = "";
    if (fixSet.has(test)) cls = "a";
    else if (inClosure.length) cls = "b";
    else if (code.every((f) => CONFIGLIKE.test(f))) {
      cls = "c";
      detail = [...new Set([...nonCode.map(nonCodeKind), ...code.map(() => "config")])].join(", ");
    } else {
      cls = "d";
      const data = inspect(sollFix, test);
      const dirEdges = (data?.edges ?? []).filter((e) => e.from === test && !path.extname(e.to) && e.rawSpecifier);
      const hops = [];
      for (const e of dirEdges) {
        const m = /^@trpc\/([^/]+)\/(.+)$/.exec(e.rawSpecifier);
        if (!m) continue;
        for (const ext of [".ts", ".tsx", "/index.ts"]) {
          const cand = `packages/${m[1]}/src/${m[2]}${ext}`;
          if (!fs.existsSync(path.join(root, cand))) continue;
          const nodes = new Set((inspect(sollFix, cand)?.nodes ?? []).map((n) => n.path));
          if (code.some((f) => nodes.has(f))) hops.push({ specifier: e.rawSpecifier, resolvedBySoll: e.to, aliasTarget: cand });
          break;
        }
      }
      detail = hops.length ? "alias import resolved to a directory; the alias target reaches the changed file" : "other";
      rec.dHops = rec.dHops ?? {};
      rec.dHops[test] = hops;
    }
    rec.misses.push({
      test,
      changedInputs: m.changedInputs,
      class: cls,
      detail,
      mainSelects: mainSet.has(test),
      fixSelects: fixSet.has(test),
      codeInputs: code,
      codeInClosure: inClosure,
      alsoNonCode: cls === "a" || cls === "b" ? nonCode.map(nonCodeKind) : [],
    });
  }
  for (const o of c.staticOverSelections) {
    const data = inspect(sollMain, o.test);
    const edges = data?.edges ?? [];
    const per = [];
    for (const f of o.viaChanged) {
      const all = reach(edges, o.test, f, () => true);
      const value = reach(edges, o.test, f, (e) => !e.isTypeOnly);
      const runtime = reach(edges, o.test, f, (e) => {
        if (e.isTypeOnly) return false;
        if (!e.rawSpecifier) return false;
        const s = surviving(e.from);
        return s ? s.has(e.rawSpecifier) : true;
      });
      let reason;
      if (!all) reason = "not reachable in inspect";
      else if (!value) reason = "type-only";
      else if (!runtime) reason = "type-position";
      else reason = "runtime-chain";
      per.push({ file: f, reason });
    }
    const rs = new Set(per.map((p) => p.reason));
    let reason;
    if (rs.has("runtime-chain")) reason = "runtime-chain";
    else if (rs.has("not reachable in inspect")) reason = "not reachable in inspect";
    else if (rs.has("type-position")) reason = "type-position";
    else reason = "type-only";
    rec.over.push({ test: o.test, viaChanged: o.viaChanged, perFile: per, reason });
  }
  out.commits.push(rec);
  fs.writeFileSync(outFile, JSON.stringify(out, null, 2));
  console.error(c.commit.slice(0, 9), rec.mainReproduced, rec.misses.length, rec.over.length);
}
