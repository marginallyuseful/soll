import fs from "node:fs";

const args = process.argv.slice(2);
const get = (flag, def) => {
  const i = args.indexOf(flag);
  return i >= 0 ? args[i + 1] : def;
};
const chain = JSON.parse(fs.readFileSync(get("--chain"), "utf8"));
const outFile = get("--out");
const step1Commit = get("--commit", "7661fc0d3");
const step1Test = get("--test", "unstable-core-do-not-import/stream/jsonl.test.ts");
const step1File = get("--file", "unstable-core-do-not-import/http/resolveResponse.ts");

const short = (p) => p.replace("packages/server/src/", "");
const reps = [
  ["7661fc0d3", "stream/jsonl.test.ts", "http/contentType.ts"],
  ["c9c211fa5", "stream/jsonl.test.ts", "http/types.ts"],
  ["6ccaf04b0", "stream/sse.test.ts", "stream/jsonl.ts"],
  ["a2f90fc96", "stream/jsonl.test.ts", "error/TRPCError.ts"],
  ["d3c4051f0", "utils/withPing.test.ts", "clientish/inference.ts"],
  ["d3c4051f0", "stream/jsonl.test.ts", "procedure.ts"],
  ["d3c4051f0", "stream/jsonl.test.ts", "@trpc/server/index.ts"],
  ["2c5b6a8c6", "stream/jsonl.test.ts", "createProxy.ts"],
];

const rows = [];
for (const c of chain.pairs) {
  const orig = c.modes.orig.pairs;
  const rew = c.modes.rewrite.pairs;
  for (let i = 0; i < orig.length; i++) {
    const po = orig[i];
    const pr = rew[i];
    for (const f of Object.keys(po.files)) {
      const fo = po.files[f];
      const fr = pr.files[f];
      const chainKind = fo.nameChainValue.found ? "value" : fo.nameChainAll.found ? "type-names-only" : "none";
      rows.push({
        commit: c.commit,
        test: po.test,
        changedFile: f,
        orig: {
          changedFileInSollClosure: { main: fo.inSollClosureMain, fix: fo.inSollClosureFix },
          selectsTest: { mainBase: po.mainSelectsBase, fixBase: po.fixSelectsBase, mainChanged: po.mainSelectsTest, fixChanged: po.fixSelectsTest },
        },
        rewrite: {
          changedFileInSollClosure: { main: fr.inSollClosureMain, fix: fr.inSollClosureFix },
          selectsTest: { main: pr.mainSelectsTest, fix: pr.fixSelectsTest },
          modelOfMainBfsSelects: pr.simMainSelectsTest,
          pathCount: fr.pathCount,
          pathCountExact: fr.pathCountExact,
          reachedViaMainBfs: pr.simChainToTest,
        },
        nameChain: { kind: chainKind, all: fo.nameChainAll, value: fo.nameChainValue },
        conclusion:
          pr.mainSelectsTest && pr.fixSelectsTest
            ? "no barrel skip: soll selects once the alias import is resolved; miss comes from the unresolved alias (class d)"
            : fr.inSollClosureMain
              ? chainKind === "value"
                ? "bug candidate: name chain exists and soll skips"
                : "condition: no name chain and soll skips"
              : "not in graph",
        breakPoint: fo.inSollClosureMain ? null : "edge test -> `@trpc/server/__tests__/<resource>` resolved to the directory packages/server (no outgoing edges)",
      });
    }
  }
}

const pick = (c, t, f) => rows.find((r) => r.commit.startsWith(c) && r.test.endsWith(t) && r.changedFile.endsWith(f));
const table = reps.map(([c, t, f]) => {
  const r = pick(c, t, f);
  return r && {
    pair: `${c} ${t} x ${f}`,
    nameChain: r.nameChain.kind,
    origInSollClosure: r.orig.changedFileInSollClosure.main,
    origSelects: r.orig.selectsTest,
    rewriteSelects: r.rewrite.selectsTest,
    conclusion: r.conclusion,
    breakPoint: r.breakPoint,
  };
});

const cc = chain.pairs.find((c) => c.commit.startsWith(step1Commit));
const po = cc.modes.orig.pairs.find((p) => p.test.endsWith(step1Test));
const pr = cc.modes.rewrite.pairs.find((p) => p.test.endsWith(step1Test));
const fk = Object.keys(po.files).find((k) => k.endsWith(step1File));
const edgeId = new Map();
const edges = [];
const paths = po.files[fk] && pr.files[fk].shortestPaths.map((p) =>
  p.map((e) => {
    const k = [e.from, e.to, e.spec].join("|");
    if (!edgeId.has(k)) {
      edgeId.set(k, edges.length);
      edges.push({ id: edges.length, from: short(e.from), to: short(e.to), spec: e.spec, names: e.names, nameCount: e.names.length, wildcard: e.wildcard, fromIsBarrel: e.fromIsBarrel, toIsBarrel: e.toIsBarrel });
    }
    return edgeId.get(k);
  }),
);
const step1 = {
  commit: step1Commit,
  test: step1Test,
  changedFile: step1File,
  orig: { changedFileInSollClosure: po.files[fk].inSollClosureMain, pathCount: po.files[fk].pathCount, selectsTest: { mainBase: po.mainSelectsBase, fixBase: po.fixSelectsBase } },
  rewrite: {
    pathCount: pr.files[fk].pathCount,
    pathCountExact: pr.files[fk].pathCountExact,
    pathsAsEdgeIds: paths,
    edges,
    selectsTest: { main: pr.mainSelectsTest, fix: pr.fixSelectsTest },
    reachedViaMainBfs: pr.simChainToTest,
  },
  nameChain: { all: po.files[fk].nameChainAll, value: po.files[fk].nameChainValue },
};

const agree = rows.filter((r) => r.rewrite.modelOfMainBfsSelects === r.rewrite.selectsTest.main).length;
const summary = {
  pairsTestChangedFile: rows.length,
  origSelectsAny: rows.filter((r) => r.orig.selectsTest.mainBase || r.orig.selectsTest.fixBase || r.orig.selectsTest.mainChanged || r.orig.selectsTest.fixChanged).length,
  origChangedFileInClosure: rows.filter((r) => r.orig.changedFileInSollClosure.main || r.orig.changedFileInSollClosure.fix).length,
  rewriteMainSelects: rows.filter((r) => r.rewrite.selectsTest.main).length,
  rewriteFixSelects: rows.filter((r) => r.rewrite.selectsTest.fix).length,
  rewriteChangedFileInClosure: rows.filter((r) => r.rewrite.changedFileInSollClosure.main).length,
  modelAgreesWithMain: agree,
  nameChain: { value: rows.filter((r) => r.nameChain.kind === "value").length, typeNamesOnly: rows.filter((r) => r.nameChain.kind === "type-names-only").length, none: rows.filter((r) => r.nameChain.kind === "none").length },
};
fs.writeFileSync(outFile, JSON.stringify({ summary, step1, step2Table: table, rows }, null, 1));
console.log(JSON.stringify(summary), table.length);
