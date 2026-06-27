/**
 * Shared types for the soundness shadow validation harness.
 *
 * These types define the contract between test-result parsing, flip
 * computation, selection comparison, and report aggregation. They are
 * the foundation of the trust-critical validation pipeline.
 */

export type TestStatus = "pass" | "fail" | "skip";

export interface TestResult {
  id: string;
  status: TestStatus;
  file?: string;
}

export type GroundTruthSource = "replay" | "red-ci";

export type MissTag = "resolver-gap" | "missing-deopt" | "untagged";

export interface ChangeRecord {
  repo: string;
  changeId: string;
  source: GroundTruthSource;
  selected: string[];
  flips: string[];
  totalTests: number;
  sound: boolean;
  misses: string[];
  prunedFraction: number;
}
