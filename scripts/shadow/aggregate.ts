/**
 * Report aggregation and strict-zero validation for soundness shadow validation.
 *
 * This module implements the final aggregation step that rolls many ChangeRecords
 * into a Report with two headline numbers:
 *   (a) totalMisses: count of unsound changes
 *   (b) medianPruningMessy: median prunedFraction over messy repos only
 *
 * The validateReport function enforces the brief's STRICT-ZERO bar: every miss
 * must be tagged with a root cause (resolver-gap or missing-deopt), and both
 * headline numbers must be present (not NaN, not empty).
 *
 * Why strict-zero: Untagged misses represent undiagnosed soundness violations.
 * The validation gate prevents shipping a report that claims soundness without
 * accounting for every observed underselection.
 *
 * Why median-over-messy-only: Messy repos (large, complex dependency graphs)
 * are the target workload for pruning. Clean repos provide baseline data but
 * don't represent the optimization's value proposition.
 */

import type { ChangeRecord, MissTag } from "./types.ts";

/**
 * Metadata for one repository in the experiment corpus.
 */
export interface RepoMeta {
  repo: string;
  messy: boolean;
}

/**
 * A single underselection miss with its root-cause tag.
 */
export interface TaggedMiss {
  repo: string;
  changeId: string;
  testIds: string[];
  tag: MissTag;
}

/**
 * Per-repo pruning distribution summary.
 */
export interface RepoPruning {
  repo: string;
  messy: boolean;
  median: number;
  n: number;
}

/**
 * Final validation report with headline numbers and tagged misses.
 */
export interface Report {
  totalMisses: number;
  misses: TaggedMiss[];
  medianPruningMessy: number;
  perRepoPruning: RepoPruning[];
}

/**
 * Compute the median of a numeric array.
 *
 * Returns NaN for empty input. For even-length arrays, returns the average
 * of the two middle values.
 */
function median(nums: number[]): number {
  if (nums.length === 0) return NaN;

  const sorted = [...nums].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);

  if (sorted.length % 2 === 0) {
    return (sorted[mid - 1] + sorted[mid]) / 2;
  }

  return sorted[mid];
}

/**
 * Aggregate many ChangeRecords into a final Report.
 *
 * @param records - All change records from the experiment
 * @param repos - Metadata for all repos in the corpus
 * @param tags - Map from `${repo}:${changeId}` to root-cause tag; absent entries default to "untagged"
 * @returns Report with headline numbers and tagged misses
 *
 * Semantics:
 * - totalMisses: count of records where sound === false
 * - misses: For each unsound record, a TaggedMiss with testIds from record.misses
 *   and tag from the tags map (default "untagged")
 * - medianPruningMessy: median prunedFraction across all records in messy repos
 *   (NaN if no messy repo records exist)
 * - perRepoPruning: For each repo in `repos`, the median prunedFraction of that
 *   repo's records, plus messy flag and record count. Sorted by repo name.
 *   Repos with zero records get median NaN and n 0.
 */
export function aggregate(
  records: ChangeRecord[],
  repos: RepoMeta[],
  tags: Record<string, MissTag>,
): Report {
  const totalMisses = records.filter((r) => !r.sound).length;

  const misses: TaggedMiss[] = records
    .filter((r) => !r.sound)
    .map((r) => ({
      repo: r.repo,
      changeId: r.changeId,
      testIds: r.misses,
      tag: tags[`${r.repo}:${r.changeId}`] ?? "untagged",
    }));

  const repoMetaMap = new Map(repos.map((r) => [r.repo, r]));

  const messyRepoRecords = records.filter((r) => {
    const meta = repoMetaMap.get(r.repo);
    return meta?.messy === true;
  });

  const medianPruningMessy = median(
    messyRepoRecords.map((r) => r.prunedFraction),
  );

  const perRepoPruning: RepoPruning[] = repos
    .map((repoMeta) => {
      const repoRecords = records.filter((r) => r.repo === repoMeta.repo);
      const repoMedian = median(repoRecords.map((r) => r.prunedFraction));

      return {
        repo: repoMeta.repo,
        messy: repoMeta.messy,
        median: repoMedian,
        n: repoRecords.length,
      };
    })
    .sort((a, b) => a.repo.localeCompare(b.repo));

  return {
    totalMisses,
    misses,
    medianPruningMessy,
    perRepoPruning,
  };
}

/**
 * Validate a Report against the strict-zero bar.
 *
 * Returns a list of human-readable problem descriptions. An empty array
 * means the report meets the bar and can be shipped.
 *
 * Problems detected:
 * - Any miss with tag "untagged" (undiagnosed soundness violation)
 * - medianPruningMessy is NaN (no messy repo data to support pruning claim)
 * - perRepoPruning is empty (no per-repo data)
 *
 * @param report - The report to validate
 * @returns Array of problem descriptions; empty if valid
 */
export function validateReport(report: Report): string[] {
  const problems: string[] = [];

  for (const miss of report.misses) {
    if (miss.tag === "untagged") {
      problems.push(`Untagged miss: ${miss.repo}:${miss.changeId}`);
    }
  }

  if (Number.isNaN(report.medianPruningMessy)) {
    problems.push("No messy repo data: medianPruningMessy is NaN");
  }

  if (report.perRepoPruning.length === 0) {
    problems.push("No per-repo pruning data");
  }

  return problems;
}
