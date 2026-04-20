import type {
  FullConfig,
  FullResult,
  Reporter,
  Suite,
  TestCase,
  TestResult,
} from "@playwright/test/reporter";

/**
 * Experiment 01 — Reporter Skip (Negative Validation)
 *
 * Hypothesis:
 *   H1: Mutating suite.allTests() annotations in onBegin does NOT prevent execution.
 *   H2: There is no test.skip() or abort mechanism available in onTestBegin.
 *
 * This reporter attempts to "skip" api.spec.ts tests by pushing a skip annotation
 * onto them in onBegin, then observes whether they execute anyway.
 */
export default class ReporterSkipExperiment implements Reporter {
  private results: Array<{ title: string; status: string; file: string }> = [];

  onBegin(_config: FullConfig, suite: Suite): void {
    const all = suite.allTests();
    console.log(`[experiment-01] onBegin: ${all.length} total tests`);

    for (const test of all) {
      const file = test.location.file;
      if (file.endsWith("api.spec.ts")) {
        // Attempt to prevent execution by adding a skip annotation.
        // H1: We expect this mutation to have no effect — Playwright has already
        // scheduled execution before onBegin fires.
        test.annotations.push({ type: "skip", description: "soll: not affected" });
        console.log(
          `[experiment-01] onBegin: pushed skip annotation onto "${test.title}" (${file})`,
        );
      }
    }
  }

  onTestBegin(test: TestCase, _result: TestResult): void {
    const file = test.location.file;
    if (file.endsWith("api.spec.ts")) {
      // H2: If this fires, the test is executing despite the skip annotation —
      // proving reporters have no abort mechanism.
      console.log(
        `[experiment-01] onTestBegin: api.spec.ts test "${test.title}" is RUNNING (annotations=${JSON.stringify(test.annotations)})`,
      );
    }
  }

  onTestEnd(test: TestCase, result: TestResult): void {
    this.results.push({
      title: test.title,
      status: result.status,
      file: test.location.file,
    });
  }

  onEnd(_result: FullResult): void {
    // Surface collected results for run.ts to parse from stdout.
    console.log(
      `[experiment-01-results] ${JSON.stringify(this.results)}`,
    );
  }
}
