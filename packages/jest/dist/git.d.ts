/**
 * Git helpers for detecting changed files via merge-base diff.
 *
 * All functions accept a `cwd` parameter for testability and to support
 * monorepo setups where the Jest project root differs from the git root.
 */
/**
 * Detects the default branch of the repository (`main` or `master`).
 *
 * Checks local branch names — returns `"main"` if it exists, otherwise
 * falls back to `"master"`.
 */
export declare function getDefaultBranch(cwd: string): string;
/**
 * Returns the merge-base commit hash between HEAD and the given branch.
 *
 * This is the most recent common ancestor — the point where the current
 * branch diverged from `branch`.
 */
export declare function getMergeBase(cwd: string, branch: string): string;
/**
 * Returns the list of files changed since the merge-base with the default branch,
 * plus any uncommitted changes. All paths are returned as absolute paths.
 *
 * Combines:
 * 1. `git diff --name-only <merge-base>...HEAD` — committed changes on the branch
 * 2. `git diff --name-only HEAD` — staged + unstaged uncommitted changes
 * 3. Untracked files via `git ls-files --others --exclude-standard`
 *
 * @param cwd - Working directory (must be inside the git repo)
 * @param defaultBranch - Override the default branch detection (for testing)
 */
export declare function getChangedFiles(cwd: string, defaultBranch?: string): string[];
//# sourceMappingURL=git.d.ts.map