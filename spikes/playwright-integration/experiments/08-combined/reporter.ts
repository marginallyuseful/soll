/**
 * Custom reporter for experiment 08.
 *
 * Reads the `_soll-recording` attachment in `onTestEnd` for each non-skipped
 * test and aggregates a URL mapping.  Writes a summary to `.tmp/reporter-output.json`
 * after all tests complete so run.ts can verify counts and URL presence.
 *
 * Skipped tests increment the skippedCount but are not recorded in mappings
 * (they have no attachment).
 */

import type { Reporter, TestCase, TestResult, FullResult } from "@playwright/test/reporter";
import { writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = dirname(fileURLToPath(import.meta.url));

/** Per-test entry stored in reporter-output.json. */
interface TestMapping {
  /** Full test title as reported by Playwright. */
  testTitle: string;
  /** Basename of the test file (e.g. "home.spec.ts"). */
  testFile: string;
  /** Final test status from Playwright. */
  status: string;
  /** URLs observed during this test via the fixture's page.on('response'). */
  urls: string[];
}

class SollReporter implements Reporter {
  private mappings: TestMapping[] = [];
  private skippedCount = 0;
  private recordedCount = 0;

  /**
   * Called once per test after it finishes.
   *
   * Skipped tests are counted but not mapped.  For all other statuses, the
   * `_soll-recording` attachment is decoded and stored.
   */
  onTestEnd(test: TestCase, result: TestResult): void {
    if (result.status === "skipped") {
      this.skippedCount++;
      return;
    }

    const attachment = result.attachments.find((a) => a.name === "_soll-recording");

    if (attachment?.body) {
      let urls: string[] = [];
      try {
        urls = JSON.parse(attachment.body.toString("utf8")) as string[];
      } catch {
        // Body was not valid JSON — urls stays empty.
      }

      this.mappings.push({
        testTitle: test.title,
        testFile: test.location.file.split("/").pop() ?? test.location.file,
        status: result.status,
        urls,
      });
      this.recordedCount++;
    }
  }

  /**
   * Called once after all tests have completed.
   *
   * Writes the aggregated results to `.tmp/reporter-output.json` for
   * consumption by run.ts.
   */
  onEnd(_result: FullResult): void {
    const outputDir = join(__dirname, ".tmp");
    mkdirSync(outputDir, { recursive: true });

    const output = {
      summary: {
        total: this.skippedCount + this.recordedCount,
        skipped: this.skippedCount,
        recorded: this.recordedCount,
      },
      mappings: this.mappings,
    };

    writeFileSync(
      join(outputDir, "reporter-output.json"),
      JSON.stringify(output, null, 2) + "\n",
      "utf8",
    );
  }
}

export default SollReporter;
