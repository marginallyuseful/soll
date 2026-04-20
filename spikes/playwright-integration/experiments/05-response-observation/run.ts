/**
 * Experiment 05 — run.ts
 *
 * Proves that `page.on('response')` fires for all in-page request types
 * (document, script, stylesheet, fetch/XHR) and that `response.url()`,
 * `response.status()`, and `response.headers()` are reliably available
 * without accessing the body.
 *
 * Runs the test 3 times to verify consistency, parses the RESPONSES_JSON
 * sentinel line from stdout, and writes result.json.
 *
 * Exits 0 regardless of hypothesis outcome — the experiment always succeeds.
 */

import { join, dirname } from "path";
import { fileURLToPath } from "url";
import { writeFile } from "fs/promises";
import { spawnSync } from "child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const spikeRoot = join(__dirname, "../..");
const resultPath = join(__dirname, "result.json");

/** A single captured response record. */
interface ResponseRecord {
  url: string;
  status: number;
  contentType: string;
}

/** Classification of a response by content-type. */
type ResponseType = "document" | "script" | "stylesheet" | "fetch" | "other";

/**
 * Runs the Playwright test for `record.spec.ts` once and returns stdout+stderr.
 * Uses `--reporter=line` to ensure console.log output from tests is forwarded.
 */
function runPlaywright(): string {
  const proc = spawnSync(
    "bunx",
    [
      "playwright",
      "test",
      "record.spec.ts",
      "--config",
      join(__dirname, "playwright.config.ts"),
      "--reporter=line",
    ],
    {
      cwd: spikeRoot,
      encoding: "utf8",
      stdio: "pipe",
      env: { ...process.env },
    },
  );
  return (proc.stdout ?? "") + (proc.stderr ?? "");
}

/**
 * Parses the RESPONSES_JSON sentinel line from Playwright output.
 * Returns the array of ResponseRecord objects, or an empty array if not found.
 */
function parseResponses(output: string): ResponseRecord[] {
  const match = output.match(/RESPONSES_JSON:(\{.*\})/);
  if (!match) return [];
  try {
    const parsed = JSON.parse(match[1]) as { responses: ResponseRecord[] };
    return parsed.responses;
  } catch {
    return [];
  }
}

/**
 * Classifies a ResponseRecord by its Content-Type header.
 * Maps to one of the four expected types the hypothesis covers.
 */
function classifyResponse(record: ResponseRecord): ResponseType {
  const ct = record.contentType.toLowerCase();
  if (ct.includes("text/html")) return "document";
  if (ct.includes("javascript")) return "script";
  if (ct.includes("text/css")) return "stylesheet";
  if (ct.includes("application/json")) return "fetch";
  return "other";
}

/**
 * Checks whether the Playwright output indicates the test passed.
 * Looks for "1 passed" in the output.
 */
function testPassed(output: string): boolean {
  return /1\s+passed/i.test(output);
}

console.log("[experiment-05] Running URL-only response observation (3 runs)…");

const allRunResponses: ResponseRecord[][] = [];
const runPassed: boolean[] = [];

for (let i = 1; i <= 3; i++) {
  console.log(`[experiment-05] Run ${i}/3…`);
  const output = runPlaywright();
  console.log(`[experiment-05] Run ${i} output:\n${output}`);
  const responses = parseResponses(output);
  allRunResponses.push(responses);
  runPassed.push(testPassed(output));
  console.log(`[experiment-05] Run ${i}: ${responses.length} responses recorded, passed=${testPassed(output)}`);
}

// Build urlsByType from the first run (all runs should be consistent).
const urlsByType: Record<ResponseType, string[]> = {
  document: [],
  script: [],
  stylesheet: [],
  fetch: [],
  other: [],
};

for (const record of allRunResponses[0]) {
  const type = classifyResponse(record);
  urlsByType[type].push(record.url);
}

// Verify all 4 required types are present in each run.
const requiredTypes: ResponseType[] = ["document", "script", "stylesheet", "fetch"];

const allRunsHaveAllTypes = allRunResponses.every((responses) => {
  const types = new Set(responses.map(classifyResponse));
  return requiredTypes.every((t) => types.has(t));
});

// Check consistency across runs: same set of URLs in all 3 runs.
const firstRunUrls = new Set(allRunResponses[0].map((r) => r.url));
const threeRunsConsistent =
  allRunResponses.every((responses) => {
    const urls = new Set(responses.map((r) => r.url));
    return (
      urls.size === firstRunUrls.size &&
      [...firstRunUrls].every((u) => urls.has(u))
    );
  }) && runPassed.every(Boolean);

const appBehaviorPreserved = runPassed.every(Boolean);

const urlsRecorded = allRunResponses[0].length;

// The hypothesis is confirmed when:
//   - all 4 URL types are present in every run
//   - app behaviour is preserved (test passes) in all 3 runs
//   - results are consistent across all 3 runs
const hypothesis =
  allRunsHaveAllTypes && appBehaviorPreserved && threeRunsConsistent
    ? "confirmed"
    : "rejected";

// Build evidence string.
const presentTypes = requiredTypes.filter((t) => urlsByType[t].length > 0);
const missingTypes = requiredTypes.filter((t) => urlsByType[t].length === 0);
const evidenceParts: string[] = [];
if (presentTypes.length > 0) {
  evidenceParts.push(`Captured ${presentTypes.join(", ")} responses`);
}
if (missingTypes.length > 0) {
  evidenceParts.push(`Missing: ${missingTypes.join(", ")}`);
}
evidenceParts.push(
  `App behaviour preserved: ${appBehaviorPreserved}`,
  `3/3 runs consistent: ${threeRunsConsistent}`,
);
const evidence = evidenceParts.join(". ");

const result = {
  hypothesis,
  urlsRecorded,
  urlsByType: {
    document: urlsByType.document,
    script: urlsByType.script,
    stylesheet: urlsByType.stylesheet,
    fetch: urlsByType.fetch,
  },
  appBehaviorPreserved,
  threeRunsConsistent,
  evidence,
};

await writeFile(resultPath, JSON.stringify(result, null, 2) + "\n", "utf8");
console.log("[experiment-05] result.json written:");
console.log(JSON.stringify(result, null, 2));

// Always exit 0 — the experiment succeeds regardless of hypothesis outcome.
process.exit(0);
