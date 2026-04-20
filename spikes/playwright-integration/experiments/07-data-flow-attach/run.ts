/**
 * Experiment 07 — run.ts
 *
 * Proves that JSON data attached via `testInfo.attach()` in a fixture is
 * available in the reporter's `onTestEnd` callback via `result.attachments`.
 * This validates the fixture→reporter data channel.
 *
 * Hypotheses being tested:
 *   H1: testInfo.attach('_soll-recording', {body: JSON, contentType}) creates
 *       an attachment accessible in reporter.onTestEnd.
 *   H2: result.attachments contains the attachment with matching name.
 *   H3: attachment.body is a Buffer containing the exact JSON we attached.
 *   H4: Underscore-prefixed names (_soll-*) work for custom reporters.
 *   H5: Multiple tests' attachments are independent (no cross-contamination).
 *
 * Steps:
 *   1. Run `bunx playwright test` with the experiment's config.
 *   2. Read `.tmp/recordings.json` written by the custom reporter.
 *   3. Verify the structure and cross-contamination expectations.
 *   4. Write `result.json`.
 *
 * Always exits 0 — the experiment succeeds regardless of hypothesis outcome.
 */

import { join, dirname } from "path";
import { fileURLToPath } from "url";
import { writeFile, readFile } from "fs/promises";
import { spawnSync } from "child_process";

const __dirname = dirname(fileURLToPath(import.meta.url));
const spikeRoot = join(__dirname, "../..");
const recordingsPath = join(__dirname, ".tmp", "recordings.json");
const resultPath = join(__dirname, "result.json");

/** Per-test recording entry as written by reporter.ts. */
interface TestRecording {
  title: string;
  urls: string[];
  attachmentFound: boolean;
  jsonParseable: boolean;
}

/**
 * Runs `bunx playwright test` with the experiment config and returns
 * combined stdout + stderr.
 */
function runPlaywright(): { output: string; exitCode: number } {
  const proc = spawnSync(
    "bunx",
    [
      "playwright",
      "test",
      "--config",
      join(__dirname, "playwright.config.ts"),
    ],
    {
      cwd: spikeRoot,
      encoding: "utf8",
      stdio: "pipe",
      env: { ...process.env },
    },
  );
  return {
    output: (proc.stdout ?? "") + (proc.stderr ?? ""),
    exitCode: proc.status ?? 1,
  };
}

console.log("[experiment-07] Running testInfo.attach() data-flow test…");

const { output, exitCode } = runPlaywright();
console.log("[experiment-07] Playwright output:\n" + output);
console.log("[experiment-07] Exit code:", exitCode);

// Read the recordings written by the custom reporter.
let recordings: TestRecording[] = [];
let readError: string | null = null;

try {
  const raw = await readFile(recordingsPath, "utf8");
  recordings = JSON.parse(raw) as TestRecording[];
} catch (err) {
  readError = String(err);
  console.error("[experiment-07] Failed to read recordings.json:", readError);
}

// --- Verify hypotheses ---

const testCount = recordings.length;

// H1 + H2: every test has an attachment found.
const attachmentReadable = recordings.every((r) => r.attachmentFound);

// H3: every attachment body was valid JSON.
const jsonParseable = recordings.every((r) => r.jsonParseable);

// Find the two expected tests by title substring.
const homeTest = recordings.find((r) => r.title.includes("navigate home"));
const notFoundTest = recordings.find((r) =>
  r.title.includes("navigate to nonexistent"),
);

const test1Urls = homeTest?.urls.length ?? 0;
const test2Urls = notFoundTest?.urls.length ?? 0;

// H5: no cross-contamination — URLs from test 2 should not appear in test 1
// and vice versa (except they might share a base URL coincidentally, so we
// check that no URL unique to one test appears in the other).
//
// Test 1 loads / + assets + /api/data.  Test 2 loads /nothing.
// The URL /nothing should NOT appear in test 1's list.
// The URL /api/data should NOT appear in test 2's list (404 page has no JS).
let noCrossContamination = false;
if (homeTest && notFoundTest) {
  const homeUrls = new Set(homeTest.urls);
  const notFoundUrls = new Set(notFoundTest.urls);

  // /nothing should only be in test 2
  const nothingOnlyInTest2 = !homeUrls.has(
    "http://localhost:3999/nothing",
  );

  // /api/data should only be in test 1 (test 2 gets a plain 404, no scripts)
  const apiOnlyInTest1 = !notFoundUrls.has(
    "http://localhost:3999/api/data",
  );

  noCrossContamination = nothingOnlyInTest2 && apiOnlyInTest1;
}

// Overall hypothesis: all checks pass.
const hypothesis =
  testCount === 2 &&
  attachmentReadable &&
  jsonParseable &&
  test1Urls >= 4 &&
  test2Urls >= 1 &&
  noCrossContamination
    ? "confirmed"
    : "rejected";

// Build a human-readable evidence string.
const evidenceParts: string[] = [
  `${testCount} test(s) recorded`,
  `attachmentReadable=${attachmentReadable}`,
  `jsonParseable=${jsonParseable}`,
  `test1Urls=${test1Urls}`,
  `test2Urls=${test2Urls}`,
  `noCrossContamination=${noCrossContamination}`,
];
if (readError) {
  evidenceParts.push(`readError=${readError}`);
}
const evidence = evidenceParts.join(", ");

const result = {
  hypothesis,
  testCount,
  test1Urls,
  test2Urls,
  attachmentReadable,
  jsonParseable,
  noCrossContamination,
  evidence,
};

await writeFile(resultPath, JSON.stringify(result, null, 2) + "\n", "utf8");
console.log("[experiment-07] result.json written:");
console.log(JSON.stringify(result, null, 2));

// Always exit 0.
process.exit(0);
