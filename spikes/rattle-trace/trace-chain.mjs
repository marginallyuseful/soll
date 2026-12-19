import { execFileSync, spawnSync } from "node:child_process";
import { createRequire } from "node:module";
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
const pairsFile = get("--pairs");
const outFile = path.resolve(get("--out"));
const only = get("--only");
const maxPaths = Number(get("--max-paths", "40"));
const showPaths = Number(get("--show-paths", "6"));
const ts = createRequire(path.resolve(get("--ts", root)) + "/")("typescript");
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

const isFile = (p) => {
  try {
    return fs.statSync(path.join(root, p)).isFile();
  } catch {
    return false;
  }
};
function probe(base) {
  for (const c of [base, base + ".ts", base + ".tsx", path.join(base, "index.ts"), path.join(base, "index.tsx")]) if (isFile(c)) return c;
  return null;
}
function resolveSpec(spec, from, aliases) {
  if (spec.startsWith(".")) return probe(path.normalize(path.join(path.dirname(from), spec)));
  for (const [k, v] of aliases) if (spec === k || spec.startsWith(k + "/")) return probe(path.join(v, spec.slice(k.length)));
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
function rewriteTree(scope, aliases) {
  let n = 0;
  for (const f of walk(scope)) {
    const src = fs.readFileSync(path.join(root, f), "utf8");
    const out = src.replace(/(from\s*|import\s*\(?\s*|import\s+)(["'])(@trpc\/[^"']+)\2/g, (m, pre, q, spec) => {
      const target = resolveSpec(spec, f, aliases);
      if (!target) return m;
      let rel = path.relative(path.dirname(f), target).replace(/\.(tsx?)$/, "");
      if (!rel.startsWith(".")) rel = "./" + rel;
      n++;
      return `${pre}${q}${rel}${q}`;
    });
    if (out !== src) fs.writeFileSync(path.join(root, f), out);
  }
  return n;
}

const models = new Map();
function model(file) {
  if (models.has(file)) return models.get(file);
  const m = { imports: [], local: new Map(), named: new Map(), nsRe: new Map(), stars: [], statements: [] };
  models.set(file, m);
  let text;
  try {
    text = fs.readFileSync(path.join(root, file), "utf8");
  } catch {
    return m;
  }
  const sf = ts.createSourceFile(file, text, ts.ScriptTarget.ESNext, true, file.endsWith("x") ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const addLocal = (n, isType) => m.local.set(n, { isType: !!isType });
  const names = (b, out = []) => {
    if (ts.isIdentifier(b)) out.push(b.text);
    else for (const e of b.elements ?? []) if (!ts.isOmittedExpression(e)) names(e.name, out);
    return out;
  };
  const visit = (node) => {
    if (ts.isImportDeclaration(node) && ts.isStringLiteral(node.moduleSpecifier)) {
      const spec = node.moduleSpecifier.text;
      const c = node.importClause;
      const rec = { spec, kind: "side-effect", names: [], typeOnly: !!c?.isTypeOnly };
      if (c) {
        if (c.name) rec.names.push({ imported: "default", typeOnly: !!c.isTypeOnly });
        if (c.namedBindings && ts.isNamespaceImport(c.namedBindings)) rec.kind = "namespace";
        else if (c.namedBindings) for (const el of c.namedBindings.elements) rec.names.push({ imported: (el.propertyName ?? el.name).text, typeOnly: !!(c.isTypeOnly || el.isTypeOnly) });
        if (rec.kind !== "namespace" && rec.names.length) rec.kind = "named";
        if (rec.kind === "side-effect" && c.isTypeOnly) rec.kind = "named";
      }
      m.imports.push(rec);
      m.statements.push({ spec, kind: rec.kind === "namespace" ? "import-star" : rec.kind === "named" ? "import-named" : "import-side-effect" });
    } else if (ts.isExportDeclaration(node)) {
      const spec = node.moduleSpecifier && ts.isStringLiteral(node.moduleSpecifier) ? node.moduleSpecifier.text : null;
      if (spec) {
        if (!node.exportClause) {
          m.stars.push({ spec, typeOnly: !!node.isTypeOnly });
          m.statements.push({ spec, kind: "export-star" });
        } else if (ts.isNamespaceExport(node.exportClause)) {
          m.nsRe.set(node.exportClause.name.text, { spec, typeOnly: !!node.isTypeOnly });
          m.statements.push({ spec, kind: "export-star-as" });
        } else {
          for (const el of node.exportClause.elements) m.named.set(el.name.text, { spec, src: (el.propertyName ?? el.name).text, typeOnly: !!(node.isTypeOnly || el.isTypeOnly) });
          m.statements.push({ spec, kind: "export-named-from" });
        }
      } else if (node.exportClause && ts.isNamedExports(node.exportClause)) {
        for (const el of node.exportClause.elements) addLocal(el.name.text, node.isTypeOnly || el.isTypeOnly);
      }
    } else if (ts.isExportAssignment(node)) addLocal("default", false);
    else if (node.modifiers?.some((x) => x.kind === ts.SyntaxKind.ExportKeyword)) {
      const isDefault = node.modifiers.some((x) => x.kind === ts.SyntaxKind.DefaultKeyword);
      const isType = ts.isInterfaceDeclaration(node) || ts.isTypeAliasDeclaration(node);
      if (isDefault) addLocal("default", isType);
      else if (ts.isVariableStatement(node)) for (const d of node.declarationList.declarations) for (const n of names(d.name)) addLocal(n, false);
      else if (node.name && ts.isIdentifier(node.name)) addLocal(node.name.text, isType || (ts.isModuleDeclaration(node) && false));
    }
    if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword && node.arguments[0] && ts.isStringLiteral(node.arguments[0])) {
      m.imports.push({ spec: node.arguments[0].text, kind: "namespace", names: [], typeOnly: false, dynamic: true });
      m.statements.push({ spec: node.arguments[0].text, kind: "dynamic-import" });
    }
    ts.forEachChild(node, visit);
  };
  visit(sf);
  return m;
}

function chainSearch(test, changedSet, aliases, valueOnly) {
  const resolve = (spec, from) => resolveSpec(spec, from, aliases);
  const exportNamesMemo = new Map();
  const exportNames = (file, seen = new Set()) => {
    if (exportNamesMemo.has(file)) return exportNamesMemo.get(file);
    if (seen.has(file)) return new Set();
    seen.add(file);
    const m = model(file);
    const out = new Set();
    for (const [n, v] of m.local) if (!(valueOnly && v.isType)) out.add(n);
    for (const [n, v] of m.named) if (!(valueOnly && v.typeOnly)) out.add(n);
    for (const [n, v] of m.nsRe) if (!(valueOnly && v.typeOnly)) out.add(n);
    for (const s of m.stars) {
      if (valueOnly && s.typeOnly) continue;
      const t = resolve(s.spec, file);
      if (t) for (const n of exportNames(t, seen)) if (n !== "default") out.add(n);
    }
    if (seen.size === 1) exportNamesMemo.set(file, out);
    return out;
  };
  const key = (f, n) => f + "\u0000" + n;
  const deps = (f, n) => {
    const m = model(f);
    const out = [];
    if (n === "#body") {
      for (const imp of m.imports) {
        if (valueOnly && imp.typeOnly) continue;
        const t = resolve(imp.spec, f);
        if (!t) continue;
        if (imp.kind === "named") for (const x of imp.names) { if (!(valueOnly && x.typeOnly)) out.push([t, x.imported]); }
        else out.push([t, "#all"]);
      }
    } else if (n === "#all") {
      out.push([f, "#body"]);
      for (const x of exportNames(f)) out.push([f, x]);
    } else if (m.local.has(n) && !(valueOnly && m.local.get(n).isType)) out.push([f, "#body"]);
    else if (m.named.has(n)) {
      const v = m.named.get(n);
      const t = resolve(v.spec, f);
      if (t && !(valueOnly && v.typeOnly)) out.push([t, v.src]);
    } else if (m.nsRe.has(n)) {
      const v = m.nsRe.get(n);
      const t = resolve(v.spec, f);
      if (t) out.push([t, "#all"]);
    } else {
      for (const s of m.stars) {
        if (valueOnly && s.typeOnly) continue;
        const t = resolve(s.spec, f);
        if (t && exportNames(t).has(n)) out.push([t, n]);
      }
    }
    return out;
  };
  const start = [test, "#body"];
  const prev = new Map([[key(...start), null]]);
  const queue = [start];
  while (queue.length) {
    const [f, n] = queue.shift();
    if (changedSet.has(f)) {
      const chain = [];
      for (let k = key(f, n); k; k = prev.get(k)) chain.unshift(k.replace("\u0000", " :: "));
      return { found: true, chain };
    }
    for (const d of deps(f, n)) {
      const k = key(...d);
      if (prev.has(k)) continue;
      prev.set(k, key(f, n));
      queue.push(d);
    }
  }
  return { found: false, visited: prev.size };
}

function inspect(soll, test) {
  const r = spawnSync(soll, ["inspect", test], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  return JSON.parse(r.stdout).data;
}
function affected(soll, changed) {
  const r = spawnSync(soll, ["affected", "--changed", ...changed], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  return new Set(JSON.parse(r.stdout).data.files.map((x) => (typeof x === "string" ? x : x.path)));
}

function affectedBase(soll, base) {
  const r = spawnSync(soll, ["affected", "--base", base], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  return new Set(JSON.parse(r.stdout).data.files.map((x) => (typeof x === "string" ? x : x.path)));
}

function edgeFlow(e) {
  if (e.symbols.length) return { names: e.symbols, wildcard: false };
  const st = model(e.from).statements.filter((s) => s.spec === e.rawSpecifier);
  const wild = st.some((s) => ["export-star", "export-star-as", "import-star", "dynamic-import"].includes(s.kind));
  return { names: [], wildcard: wild, statementKinds: [...new Set(st.map((s) => s.kind))] };
}

function simulateMain(data, changed) {
  const barrel = new Map(data.nodes.map((n) => [n.path, !!n.annotations.barrel]));
  const importedBy = new Map();
  const imports = new Map();
  for (const e of data.edges) {
    if (!importedBy.has(e.to)) importedBy.set(e.to, []);
    importedBy.get(e.to).push(e);
    if (!imports.has(e.from)) imports.set(e.from, []);
    imports.get(e.from).push(e);
  }
  const visited = new Map();
  const queue = [];
  const log = [];
  for (const c of changed) if (!visited.has(c)) (visited.set(c, { t: "N", via: null }), queue.push(c));
  const seeds = new Set(changed);
  while (queue.length) {
    const cur = queue.shift();
    const con = visited.get(cur);
    if (!barrel.get(cur)) {
      for (const e of importedBy.get(cur) ?? []) if (!visited.has(e.from)) (visited.set(e.from, { t: "N", via: cur }), queue.push(e.from));
      continue;
    }
    if (con.t === "U" || seeds.has(cur)) {
      for (const e of importedBy.get(cur) ?? []) if (!visited.has(e.from)) (visited.set(e.from, { t: "U", via: cur }), queue.push(e.from));
      continue;
    }
    let fwd = new Set();
    for (const e of imports.get(cur) ?? []) {
      const tc = visited.get(e.to);
      if (!tc) continue;
      if (!e.symbols.length || tc.t === "U") {
        fwd = null;
        break;
      }
      for (const s of e.symbols) fwd.add(s);
    }
    let prop = fwd;
    if (con.t === "S" && fwd) prop = new Set([...con.s].filter((s) => fwd.has(s)));
    const decisions = [];
    for (const e of importedBy.get(cur) ?? []) {
      if (visited.has(e.from)) continue;
      let nc = null;
      if (prop === null) nc = { t: "U", via: cur };
      else if (!e.symbols.length) nc = prop.size ? { t: "U", via: cur } : null;
      else {
        const inter = e.symbols.filter((s) => prop.has(s));
        nc = inter.length ? { t: "S", s: new Set(inter), via: cur } : null;
      }
      decisions.push({ barrel: cur, importer: e.from, importerSymbols: e.symbols, propagated: prop === null ? "wildcard" : [...prop], enqueued: !!nc });
      if (nc) (visited.set(e.from, nc), queue.push(e.from));
    }
    log.push(...decisions);
  }
  return { reached: visited, log };
}

function simplePaths(data, from, to, cap) {
  const adj = new Map();
  const radj = new Map();
  for (const e of data.edges) {
    if (!adj.has(e.from)) adj.set(e.from, []);
    adj.get(e.from).push(e);
    if (!radj.has(e.to)) radj.set(e.to, []);
    radj.get(e.to).push(e.from);
  }
  const canReach = new Set([to]);
  const q = [to];
  while (q.length) for (const p of radj.get(q.shift()) ?? []) if (!canReach.has(p)) (canReach.add(p), q.push(p));
  if (!canReach.has(from)) return { total: 0, exact: true, paths: [] };
  const paths = [];
  let total = 0;
  let steps = 0;
  const budget = 3e6;
  const onPath = new Set([from]);
  const stack = [];
  (function dfs(n) {
    if (steps++ > budget) return;
    if (n === to) {
      total++;
      if (paths.length < 100000) paths.push([...stack]);
      return;
    }
    for (const e of adj.get(n) ?? []) {
      if (onPath.has(e.to) || !canReach.has(e.to)) continue;
      onPath.add(e.to);
      stack.push(e);
      dfs(e.to);
      stack.pop();
      onPath.delete(e.to);
    }
  })(from);
  paths.sort((a, b) => a.length - b.length);
  return { total, exact: steps <= budget, paths: paths.slice(0, maxPaths) };
}

function fmtPath(p, data) {
  const barrel = new Map(data.nodes.filter((n) => n.annotations.barrel).map((n) => [n.path, n.annotations.barrel]));
  return p.map((e) => {
    const f = edgeFlow(e);
    return {
      from: e.from,
      to: e.to,
      spec: e.rawSpecifier ?? null,
      kind: e.kind,
      names: f.names,
      wildcard: f.wildcard,
      toIsBarrel: barrel.has(e.to) ? { star: !!barrel.get(e.to).hasStarExport } : false,
      fromIsBarrel: barrel.has(e.from) ? { star: !!barrel.get(e.from).hasStarExport } : false,
    };
  });
}

const prep = get("--prep");
if (prep) {
  git("checkout", "-q", "-f", "--detach", prep);
  if (get("--prep-mode", "rewrite") === "rewrite") {
    const n = rewriteTree("packages/server/src", aliasMap());
    git("-c", "user.name=scratch", "-c", "user.email=scratch@example.invalid", "commit", "-q", "-a", "-m", "scratch", "--no-verify");
    console.error("rewritten", n);
  }
  process.exit(0);
}
const pairs = JSON.parse(fs.readFileSync(pairsFile, "utf8"));
const out = { pairs: [] };
const aliases0 = aliasMap();
const byCommit = new Map();
for (const p of pairs) {
  if (only && !p.commit.startsWith(only)) continue;
  byCommit.set(p.commit, [...(byCommit.get(p.commit) ?? []), p]);
}
for (const [commit, ps] of byCommit) {
  const parent = git("rev-parse", commit + "^");
  const changedAll = git("diff", "--name-only", parent, commit).split("\n").filter(Boolean);
  const modes = {};
  for (const mode of ["orig", "rewrite"]) {
    git("checkout", "-q", "-f", "--detach", commit);
    models.clear();
    let rewritten = 0;
    if (mode === "rewrite") {
      rewritten = rewriteTree("packages/server/src", aliasMap());
      git("-c", "user.name=scratch", "-c", "user.email=scratch@example.invalid", "commit", "-q", "-a", "-m", "scratch", "--no-verify");
    }
    fs.rmSync(path.join(root, ".git", "soll"), { recursive: true, force: true });
    const mainSel = affected(sollMain, changedAll);
    const fixSel = affected(sollFix, changedAll);
    const mainBase = mode === "orig" ? affectedBase(sollMain, parent) : null;
    const fixBase = mode === "orig" ? affectedBase(sollFix, parent) : null;
    const per = [];
    for (const p of ps) {
      const changedFiles = p.codeInputs;
      const dm = inspect(sollMain, p.test);
      const df = inspect(sollFix, p.test);
      const pathsByFile = {};
      const sim = simulateMain(dm, changedFiles);
      for (const cf of changedFiles) {
        const inClosure = dm.nodes.some((n) => n.path === cf);
        const sp = inClosure ? simplePaths(dm, p.test, cf, maxPaths) : { total: 0, exact: true, paths: [] };
        const fixClosure = df.nodes.some((n) => n.path === cf);
        const chainAll = chainSearch(p.test, new Set([cf]), aliases0, false);
        const chainValue = chainSearch(p.test, new Set([cf]), aliases0, true);
        pathsByFile[cf] = {
          inSollClosureMain: inClosure,
          inSollClosureFix: fixClosure,
          pathCount: sp.total,
          pathCountExact: sp.exact,
          shortestPaths: sp.paths.slice(0, showPaths).map((x) => fmtPath(x, dm)),
          nameChainAll: chainAll,
          nameChainValue: chainValue,
        };
      }
      per.push({
        test: p.test,
        changed: changedFiles,
        mainSelectsBase: mainBase ? mainBase.has(p.test) : null,
        fixSelectsBase: fixBase ? fixBase.has(p.test) : null,
        mainSelectsTest: mainSel.has(p.test),
        fixSelectsTest: fixSel.has(p.test),
        simMainSelectsTest: sim.reached.has(p.test),
        simChainToTest: (() => {
          const ch = [];
          for (let f = p.test; f; f = sim.reached.get(f)?.via) {
            const c = sim.reached.get(f);
            if (!c) break;
            ch.push({ file: f, constraint: c.t === "N" ? "FromNonBarrel" : c.t === "U" ? "BarrelUnconditional" : "BarrelNamed" });
          }
          return ch;
        })(),
        simDecisionsOnPath: sim.log.filter((d) => !d.enqueued).slice(0, 12),
        files: pathsByFile,
      });
    }
    modes[mode] = { rewrittenSpecifiers: rewritten, pairs: per };
    git("checkout", "-q", "-f", commit);
  }
  out.pairs.push({ commit, modes });
  fs.writeFileSync(outFile, JSON.stringify(out, null, 1));
  console.error(commit.slice(0, 9), ps.length);
}
