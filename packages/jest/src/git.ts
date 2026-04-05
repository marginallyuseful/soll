/**
 * Git helpers for detecting changed files via merge-base diff.
 *
 * All functions accept a `cwd` parameter for testability and to support
 * monorepo setups where the Jest project root differs from the git root.
 */

import { execSync } from "child_process";
import * as fs from "fs";
import * as path from "path";

/**
 * Detects the default branch of the repository (`main` or `master`).
 *
 * Checks local branch names — returns `"main"` if it exists, otherwise
 * falls back to `"master"`.
 */
export function getDefaultBranch(cwd: string): string {
  const output = execSync("git branch --list --format='%(refname:short)'", {
    cwd,
    encoding: "utf-8",
  });
  const branchNames = output.split("\n").filter(Boolean);

  if (branchNames.includes("main")) {
    return "main";
  }
  return "master";
}

/**
 * Returns the merge-base commit hash between HEAD and the given branch.
 *
 * This is the most recent common ancestor — the point where the current
 * branch diverged from `branch`.
 */
export function getMergeBase(cwd: string, branch: string): string {
  return execSync(`git merge-base HEAD ${branch}`, {
    cwd,
    encoding: "utf-8",
  }).trim();
}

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
/**
 * Returns the absolute, real path of the git repository root.
 *
 * Resolves symlinks so the result is stable across worktrees and
 * consistent with paths returned by `getChangedFiles`.
 */
export function getGitRoot(cwd: string): string {
  return fs.realpathSync(
    execSync("git rev-parse --show-toplevel", {
      cwd,
      encoding: "utf-8",
    }).trim()
  );
}

export function getChangedFiles(cwd: string, defaultBranch?: string): string[] {
  const branch = defaultBranch ?? getDefaultBranch(cwd);
  const gitRoot = getGitRoot(cwd);

  const files = new Set<string>();

  // Committed changes since merge-base
  try {
    const mergeBase = getMergeBase(cwd, branch);
    const committed = execSync(`git diff --name-only ${mergeBase}...HEAD`, {
      cwd,
      encoding: "utf-8",
    });
    for (const f of committed.split("\n").filter(Boolean)) {
      files.add(f);
    }
  } catch {
    // merge-base fails when HEAD is the same as branch (no divergence) — that's fine
  }

  // Uncommitted changes (staged + unstaged)
  const uncommitted = execSync("git diff --name-only HEAD", {
    cwd,
    encoding: "utf-8",
  });
  for (const f of uncommitted.split("\n").filter(Boolean)) {
    files.add(f);
  }

  // Untracked files
  const untracked = execSync("git ls-files --others --exclude-standard", {
    cwd,
    encoding: "utf-8",
  });
  for (const f of untracked.split("\n").filter(Boolean)) {
    files.add(f);
  }

  // Convert to absolute paths
  return [...files].map((f) => path.resolve(gitRoot, f));
}
