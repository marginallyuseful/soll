/**
 * Flip-set computation for soundness validation.
 *
 * A "flip" is any test whose outcome changed meaningfully between base and
 * head commits. This function defines the ground truth for what counts as
 * a "true failure" in the soundness validation pipeline.
 *
 * Flip rule (biased AGAINST inflation to avoid manufacturing false violations):
 * - A test is a flip if and only if:
 *   1. pass->fail: test started failing (genuine regression)
 *   2. fail->pass: test started passing (genuine fix, outcome changed)
 *   3. skip->fail: test went from skip to fail (genuine new failure)
 *   4. Test absent in base but present as "fail" in head (newly added failing test)
 *
 * NOT flips (conservative to avoid inflating the failure set):
 * - pass->skip, fail->skip: transitions to skip are not outcome changes
 * - skip->skip: no change
 * - skip->pass: transitioning from skip to pass is not a failure
 * - Unchanged status (pass->pass, fail->fail)
 * - Tests only in head as pass or skip (newly added but not failing)
 * - Tests only in base (removed tests don't affect head outcomes)
 *
 * Rationale: The soundness claim is "soll selected all tests that FAILED in head
 * due to the change." We define "failed due to the change" as tests that either
 * transitioned to/from pass/fail states, or newly appeared as failures. Skips
 * are explicitly excluded because they don't represent test outcomes - they
 * represent tests that didn't run.
 *
 * Last-wins on duplicate IDs: if the input contains duplicate test IDs, the last
 * occurrence defines that test's status. This is defensive - well-formed test
 * results shouldn't have duplicates, but we handle it gracefully.
 */

import type { TestResult } from "./types.ts";

/**
 * Compute the set of test IDs whose outcome flipped between base and head.
 *
 * @param base - Test results from the base commit
 * @param head - Test results from the head commit
 * @returns Sorted, deduplicated array of test IDs that flipped
 */
export function computeFlips(base: TestResult[], head: TestResult[]): string[] {
  // Build status maps (last wins on duplicates)
  const baseMap = new Map<string, TestResult["status"]>();
  for (const result of base) {
    baseMap.set(result.id, result.status);
  }

  const headMap = new Map<string, TestResult["status"]>();
  for (const result of head) {
    headMap.set(result.id, result.status);
  }

  const flips = new Set<string>();

  // Check all test IDs that appear in either base or head
  const allIds = new Set([...baseMap.keys(), ...headMap.keys()]);

  for (const id of allIds) {
    const baseStatus = baseMap.get(id);
    const headStatus = headMap.get(id);

    // Case 1: Test only in head
    if (baseStatus === undefined) {
      // Only a flip if it's a fail in head (newly added failing test)
      if (headStatus === "fail") {
        flips.add(id);
      }
      continue;
    }

    // Case 2: Test only in base (removed in head)
    if (headStatus === undefined) {
      // Not a flip - removed tests don't affect head outcomes
      continue;
    }

    // Case 3: Test in both base and head
    if (baseStatus === headStatus) {
      // No change - not a flip
      continue;
    }

    // Status changed - determine if it's a flip
    // Flips: pass<->fail, skip->fail
    // NOT flips: pass->skip, fail->skip, skip->pass

    const isFlip =
      (baseStatus === "pass" && headStatus === "fail") || // pass->fail
      (baseStatus === "fail" && headStatus === "pass") || // fail->pass
      (baseStatus === "skip" && headStatus === "fail"); // skip->fail

    if (isFlip) {
      flips.add(id);
    }
  }

  // Return sorted, deduplicated array
  return Array.from(flips).sort();
}
