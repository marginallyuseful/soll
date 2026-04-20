/**
 * Experiment 01 — run.ts
 *
 * Runs the reporter-skip experiment, parses output, and writes result.json.
 * Exits 0 regardless of hypothesis outcome — the experiment itself always succeeds.
 */

import { join, dirname } from "path";
import { fileURLToPath } from "url";
import { writeFile } from "fs/promises";
import { spawnSync } from "child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const configPath = join(__dirname, "playwright.config.ts");
const resultPath = join(__dirname, "result.json");

console.log("[experiment-01] Running playwright with reporter-skip experiment…");

const proc = spawnSync(
  "bunx",
  ["playwright", "test", "--config", configPath],
  {
    cwd: join(__dirname, "../.."),
    encoding: "utf8",
    stdio: "pipe",
    env: { ...process.env },
  },
);

const output = (proc.stdout ?? "") + (proc.stderr ?? "");
console.log("[experiment-01] playwright output:\n" + output);

// Parse the structured results line emitted by reporter.onEnd.
const resultsMatch = output.match(/\[experiment-01-results\] (.+)/);
let results: Array<{ title: string; status: string; file: string }> = [];
if (resultsMatch) {
  try {
    results = JSON.parse(resultsMatch[1]);
  } catch {
    console.error("[experiment-01] Failed to parse results JSON:", resultsMatch[1]);
  }
}

const apiResults = results.filter((r) => r.file.endsWith("api.spec.ts"));
const otherResults = results.filter((r) => !r.file.endsWith("api.spec.ts"));

// H1: Did api.spec.ts tests run (status 'passed' or 'failed'), rather than 'skipped'?
const apiTestRan = apiResults.length > 0 && apiResults.every((r) => r.status !== "skipped");

// All tests ran: every collected result is passed or failed (not skipped).
const allTestsRan =
  results.length > 0 && results.every((r) => r.status !== "skipped");

// Detect if the skip annotation triggered in onBegin.
const annotationMutationAttempted = output.includes("pushed skip annotation onto");

// Detect if onTestBegin fired for api tests (confirming they executed).
const onTestBeginFiredForApi = output.includes(
  "onTestBegin: api.spec.ts test",
);

const hypothesis = apiTestRan ? "confirmed" : "rejected";

let evidence: string;
if (hypothesis === "confirmed") {
  evidence =
    `api.spec.ts tests ran with status(es) [${apiResults.map((r) => r.status).join(", ")}] ` +
    `despite skip annotation being pushed in onBegin (annotationAttempted=${annotationMutationAttempted}). ` +
    `onTestBegin fired for api tests: ${onTestBeginFiredForApi}. ` +
    `Other tests (${otherResults.length}) also ran normally. ` +
    "H1 confirmed: annotation mutation in onBegin does not prevent execution. " +
    "H2 confirmed: no skip/abort mechanism exists in onTestBegin — reporters are observation-only.";
} else {
  evidence =
    `api.spec.ts test statuses: [${apiResults.map((r) => r.status).join(", ")}]. ` +
    `annotationAttempted=${annotationMutationAttempted}, onTestBeginFired=${onTestBeginFiredForApi}. ` +
    "Unexpected: skip annotation may have taken effect — hypothesis rejected.";
}

const result = {
  hypothesis,
  apiTestRan,
  allTestsRan,
  evidence,
};

await writeFile(resultPath, JSON.stringify(result, null, 2) + "\n", "utf8");
console.log("[experiment-01] result.json written:");
console.log(JSON.stringify(result, null, 2));

// Always exit 0 — the experiment succeeds regardless of hypothesis outcome.
process.exit(0);
