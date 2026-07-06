/**
 * Red-CI commit miner for soundness-shadow-validation (SHADOW-006).
 *
 * Pure filter that identifies failed CI runs worth reproducing locally.
 * Filters by:
 * - conclusion === "failure"
 * - workflowName matches test/CI pattern (case-insensitive /test|ci|check|unit|e2e/)
 * - Deduplicates by headSha (first occurrence in input order wins)
 * - Returns sorted by headSha
 *
 * This is the pure filtering half of red-CI mining. The live `gh run list` invocation
 * and local reproducibility check are operator-driven steps in SHADOW-009.
 */

export interface GhRun {
  databaseId: number;
  headSha: string;
  conclusion: string;
  workflowName: string;
  displayTitle: string;
}

export interface RedCandidate {
  runId: number;
  headSha: string;
  workflow: string;
}

/**
 * Select red CI candidates from GitHub Actions workflow runs.
 *
 * Filters runs to those that failed in test/CI workflows, deduplicates by commit,
 * and returns sorted by headSha.
 *
 * Algorithm:
 * 1. Keep only runs with conclusion === "failure"
 * 2. Keep only runs whose workflowName matches /test|ci|check|unit|e2e/i
 * 3. Deduplicate by headSha: first occurrence in input order wins
 * 4. Sort output by headSha (string sort)
 *
 * Deduplication note: "first wins" is defined over input order, but output is sorted
 * by headSha. We collect first-per-sha during a single input-order pass, then sort
 * the result.
 *
 * @param runs - List of GitHub Actions workflow runs
 * @returns Red candidates, sorted by headSha
 */
export function selectRedCandidates(runs: GhRun[], opts?: { workflow?: string }): RedCandidate[] {
  const testWorkflowPattern = /test|ci|check|unit|e2e/i;
  // A repo can pin its test workflow by exact name (case-insensitive) via
  // RepoConfig.testWorkflow. This is REQUIRED when the workflow name doesn't
  // match the default heuristic (trpc's is literally "main") and/or when the
  // heuristic would over-match a sibling (trpc's lint workflow "autofix.ci"
  // matches /ci/). When set, ONLY that workflow is mined.
  const explicit = opts?.workflow?.toLowerCase();
  const matchesWorkflow = (name: string): boolean =>
    explicit !== undefined ? name.toLowerCase() === explicit : testWorkflowPattern.test(name);
  const seen = new Set<string>();
  const candidates: RedCandidate[] = [];

  for (const run of runs) {
    // Filter 1: Only failures
    if (run.conclusion !== "failure") {
      continue;
    }

    // Filter 2: Only the repo's test workflow (explicit name or default pattern)
    if (!matchesWorkflow(run.workflowName)) {
      continue;
    }

    // Filter 3: Deduplicate by headSha (first wins)
    if (seen.has(run.headSha)) {
      continue;
    }

    seen.add(run.headSha);
    candidates.push({
      runId: run.databaseId,
      headSha: run.headSha,
      workflow: run.workflowName,
    });
  }

  // Sort output by headSha
  return candidates.sort((a, b) => a.headSha.localeCompare(b.headSha));
}
