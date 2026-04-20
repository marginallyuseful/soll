/**
 * Custom reporter for experiment 07.
 *
 * Reads `result.attachments` in `onTestEnd` to extract the `_soll-recording`
 * attachment created by the auto-fixture in `fixtures.ts`.  Accumulates
 * per-test recordings and writes them to `.tmp/recordings.json` in `onEnd`.
 *
 * Why this reporter validates H1–H4:
 *   - H1: the attachment is created by testInfo.attach() in the fixture.
 *   - H2: result.attachments contains an entry with name `_soll-recording`.
 *   - H3: attachment.body is a Buffer; `.toString()` + JSON.parse() recovers the URLs.
 *   - H4: the underscore-prefixed name `_soll-recording` is preserved as-is.
 *
 * The output file is consumed by `run.ts` to verify H5 (no cross-contamination).
 */

import type {
  Reporter,
  TestCase,
  TestResult,
  FullResult,
} from "@playwright/test/reporter";
import { writeFileSync, mkdirSync } from "fs";
import { join, dirname } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));

/** Per-test recording entry written to `.tmp/recordings.json`. */
interface TestRecording {
  /** Full test title, e.g. "navigate home". */
  title: string;
  /** URLs recorded during this test via the auto-fixture. */
  urls: string[];
  /** Whether the `_soll-recording` attachment was found. */
  attachmentFound: boolean;
  /** Whether `attachment.body.toString()` was valid JSON. */
  jsonParseable: boolean;
}

class DataFlowReporter implements Reporter {
  private recordings: TestRecording[] = [];

  /**
   * Called once per test after it completes.
   *
   * Finds the `_soll-recording` attachment, converts its body Buffer to a
   * string, parses it as JSON, and stores the result.
   */
  onTestEnd(test: TestCase, result: TestResult): void {
    const attachment = result.attachments.find(
      (a) => a.name === "_soll-recording",
    );

    if (!attachment || !attachment.body) {
      this.recordings.push({
        title: test.title,
        urls: [],
        attachmentFound: false,
        jsonParseable: false,
      });
      return;
    }

    let urls: string[] = [];
    let jsonParseable = false;

    try {
      const raw = attachment.body.toString("utf8");
      urls = JSON.parse(raw) as string[];
      jsonParseable = true;
    } catch {
      // Body was not valid JSON — jsonParseable stays false.
    }

    this.recordings.push({
      title: test.title,
      urls,
      attachmentFound: true,
      jsonParseable,
    });
  }

  /**
   * Called once after all tests have finished.
   *
   * Writes all recordings to `.tmp/recordings.json` so that `run.ts` can
   * verify the cross-contamination hypothesis (H5).
   */
  onEnd(_result: FullResult): void {
    const outDir = join(__dirname, ".tmp");
    mkdirSync(outDir, { recursive: true });
    const outPath = join(outDir, "recordings.json");
    writeFileSync(outPath, JSON.stringify(this.recordings, null, 2) + "\n", "utf8");
  }
}

export default DataFlowReporter;
