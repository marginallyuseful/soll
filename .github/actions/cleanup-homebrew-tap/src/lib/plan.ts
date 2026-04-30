/**
 * Pure planning logic for the preview-tap cleanup action.
 *
 * Why pure: the runner shells out to GitHub's API for listing/deleting
 * formula files and releases. Isolating *which* artifacts get deleted
 * into a function with no I/O lets us unit-test every branch (closed
 * PR, open PR with stale commits, orphan formula, restrictToPrs) with
 * fast in-memory fixtures.
 */

export interface FormulaRef {
  /** Path inside the tap repo, e.g. `Formula/soll-pr-123.rb`. */
  path: string;
  prNumber: number;
}

export interface ReleaseRef {
  id: number;
  tag: string;
  prNumber: number;
  shortSha: string;
}

export interface PrInfo {
  number: number;
  state: "open" | "closed";
  /**
   * Short SHAs (8 chars) of the most recent N commits on the PR's head
   * branch. Releases whose `shortSha` is in this set are kept; everything
   * older is treated as stale.
   */
  recentShortShas: string[];
}

export type FormulaDeletionReason = "pr-closed" | "pr-not-found";

export type ReleaseDeletionReason = "pr-closed" | "pr-not-found" | "stale-commit";

export interface PlannedFormulaDeletion {
  ref: FormulaRef;
  reason: FormulaDeletionReason;
}

export interface PlannedReleaseDeletion {
  ref: ReleaseRef;
  reason: ReleaseDeletionReason;
}

export interface CleanupPlan {
  deleteFormulas: PlannedFormulaDeletion[];
  deleteReleases: PlannedReleaseDeletion[];
  /** Counts kept for logging. */
  keptFormulas: number;
  keptReleases: number;
}

export interface PlanInput {
  formulas: FormulaRef[];
  releases: ReleaseRef[];
  /** PR data, keyed by PR number. Missing key ⇒ PR not found. */
  prs: Map<number, PrInfo>;
  /**
   * If set, only artifacts whose `prNumber` is in this set are eligible
   * for pruning. Used by the closed-event entry point to avoid touching
   * artifacts owned by unrelated PRs.
   */
  restrictToPrs?: Set<number>;
}

/**
 * Decide which formula files and releases the runner should delete.
 *
 * Rules:
 * - Formula whose PR is `closed` → delete (reason: pr-closed).
 * - Formula whose PR is missing entirely → delete (reason: pr-not-found).
 * - Formula whose PR is `open` → keep (formulae are 1-per-PR; the
 *   per-commit churn lives in releases, not formula files).
 * - Release whose PR is `closed` or missing → delete.
 * - Release whose PR is `open` and whose `shortSha` is in
 *   `recentShortShas` → keep.
 * - Release whose PR is `open` but whose `shortSha` is NOT in the
 *   recent set → delete (reason: stale-commit).
 * - When `restrictToPrs` is provided, anything outside the set is
 *   skipped (neither deleted nor counted as kept).
 */
export function planCleanup(input: PlanInput): CleanupPlan {
  const inScope = (prNumber: number) =>
    input.restrictToPrs ? input.restrictToPrs.has(prNumber) : true;

  const deleteFormulas: PlannedFormulaDeletion[] = [];
  const deleteReleases: PlannedReleaseDeletion[] = [];
  let keptFormulas = 0;
  let keptReleases = 0;

  for (const ref of input.formulas) {
    if (!inScope(ref.prNumber)) continue;
    const pr = input.prs.get(ref.prNumber);
    if (pr === undefined) {
      deleteFormulas.push({ ref, reason: "pr-not-found" });
      continue;
    }
    if (pr.state === "closed") {
      deleteFormulas.push({ ref, reason: "pr-closed" });
      continue;
    }
    keptFormulas++;
  }

  for (const ref of input.releases) {
    if (!inScope(ref.prNumber)) continue;
    const pr = input.prs.get(ref.prNumber);
    if (pr === undefined) {
      deleteReleases.push({ ref, reason: "pr-not-found" });
      continue;
    }
    if (pr.state === "closed") {
      deleteReleases.push({ ref, reason: "pr-closed" });
      continue;
    }
    if (pr.recentShortShas.includes(ref.shortSha)) {
      keptReleases++;
      continue;
    }
    deleteReleases.push({ ref, reason: "stale-commit" });
  }

  return { deleteFormulas, deleteReleases, keptFormulas, keptReleases };
}
