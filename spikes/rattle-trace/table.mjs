import fs from "node:fs";

const [input, outMd, title, strip = ""] = process.argv.slice(2);
const d = JSON.parse(fs.readFileSync(input, "utf8"));
const short = (f) => (strip && f.startsWith(strip) ? f.slice(strip.length) : f);
const sec = (ms) => (ms == null ? "-" : (ms / 1000).toFixed(1));
const lines = [`# ${title}`, ""];
const b = d.baseline;
if (b) {
  const over = ((b.fullTracedMs / b.fullUntracedMs - 1) * 100).toFixed(0);
  lines.push(
    "## Tracer overhead (one run each, whole scope, parent of the first commit)",
    "",
    "| test files | untraced (s) | traced (s) | overhead | per-file traced, wall (s) | per-file traced, sum (s) | failing at baseline |",
    "|---|---|---|---|---|---|---|",
    `| ${b.tests} | ${sec(b.fullUntracedMs)} | ${sec(b.fullTracedMs)} | ${over}% | ${sec(b.perFileTracedWallMs)} | ${sec(b.perFileTracedSumMs)} | ${b.perFileFailures.length} |`,
    "",
  );
}
lines.push(
  "## Per change",
  "",
  "| commit | changed files | tests | soll | trace | union | static misses | static over-selections | suite (s) | soll subset (s) | trace rule wall (s) | trace rule sum (s) |",
  "|---|---|---|---|---|---|---|---|---|---|---|---|",
);
for (const c of d.commits) {
  lines.push(
    `| ${c.commit.slice(0, 9)} | ${c.changedFiles.length} | ${c.testsInSuite} | ${c.sollSelected.length} | ${c.traceRuns.length} | ${c.union.length} | ${c.staticMisses.length} | ${c.staticOverSelections.length} | ${sec(c.wallMs.full)} | ${sec(c.wallMs.sollSubset)} | ${sec(c.wallMs.traceRulePerFileWall)} | ${sec(c.wallMs.traceRulePerFileSum)} |`,
  );
}
lines.push("", "## Misses and over-selections by file", "");
for (const c of d.commits) {
  lines.push(`### ${c.commit.slice(0, 9)} ${c.subject}`, "", `changed: ${c.changedFiles.map(short).join(", ")}`, "");
  if (c.staticMisses.length) {
    lines.push("static misses (trace runs, soll does not):");
    for (const m of c.staticMisses) lines.push(`- ${short(m.test)} <- ${m.changedInputs.map(short).join(", ")}`);
    lines.push("");
  }
  if (c.staticOverSelections.length) {
    lines.push("static over-selections (soll selects, no traced input changed):");
    for (const m of c.staticOverSelections) lines.push(`- ${short(m.test)} <- via ${m.viaChanged.map(short).join(", ") || "?"}`);
    lines.push("");
  }
  const bad = c.exits.traceRuleFailing.length || c.exits.sollSubset;
  if (bad || c.exits.full) lines.push(`exits: suite ${c.exits.full}, soll subset ${c.exits.sollSubset}, trace rule failing: ${c.exits.traceRuleFailing.map(short).join(", ") || "none"}`, "");
}
if (d.audit) {
  const t = d.audit.tests;
  const sum = (k) => t.reduce((s, x) => s + x[k].length, 0);
  lines.push(
    `## Closure audit at ${d.audit.at.slice(0, 9)}`,
    "",
    `${t.length} tests. Traced code files that soll affected does not reach: ${sum("missesAffected")}; that inspect does not list: ${sum("missesInspect")}; dropped by the barrel filter (in inspect, not in affected): ${sum("filteredByBarrel")}. Over: ${sum("overAffected")} affected-only files never read, ${sum("overInspect")} inspect-only files never read.`,
    "",
  );
}
if (d.peakRssMb) lines.push(`Peak summed process RSS during the bench: ${d.peakRssMb.toFixed(0)} MiB`, "");
fs.writeFileSync(outMd, lines.join("\n"));
