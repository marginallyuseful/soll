/**
 * File-granular replay driver for soundness shadow validation.
 *
 * The harness compares at test-FILE granularity rather than individual test cases.
 * This is the orchestration layer that wires together:
 *   - Test suite execution (junit/tap parsing)
 *   - File-level result aggregation
 *   - Git-based change enumeration
 *   - Soll selection
 *   - Soundness comparison
 *
 * Into a reproducible ChangeRecord per commit pair.
 */

import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, relative, isAbsolute } from "node:path";
import type { ChangeRecord, TestResult } from "./types.ts";
import type { RepoConfig } from "./repos.ts";
import { resolveSetup } from "./repos.ts";
import { parseJUnit, parseTap } from "./results.ts";
import { computeFlips } from "./flip.ts";
import { compareSelection } from "./compare.ts";
import { selectTests } from "./select.ts";

export interface ReplayDeps {
  runSuite: (cwd: string, command: string) => { report: string };
  sollBin?: string;
  /**
   * Repo-relative test-file IDs to exclude from the deterministic universe.
   *
   * Quarantined files are removed from both testFiles and flips to prevent
   * nondeterministic test outcomes from producing false soundness misses.
   * Universe alignment: a quarantined file contributes to NONE of flips,
   * selected, or totalTests.
   */
  quarantine?: string[];
}

/**
 * Default runSuite implementation: spawn suite command, read report from reportGlob.
 *
 * Since replayChange manages the checkout lifecycle, this function doesn't
 * do its own git checkout - the ref to run is determined by replayChange
 * before it calls this function.
 */
function defaultRunSuite(
  repoRoot: string,
  reportGlob: string,
): (cwd: string, command: string) => { report: string } {
  return (cwd: string, command: string) => {
    const result = spawnSync("sh", ["-lc", command], {
      cwd,
      stdio: ["ignore", "pipe", "pipe"],
      encoding: "utf8",
      timeout: 300_000,
    });

    const reportPath = join(repoRoot, reportGlob);
    try {
      const report = readFileSync(reportPath, "utf8");
      return { report };
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code === "ENOENT") {
        throw new Error(
          `suite command completed but report file not found: ${reportPath} — check that suiteCommand writes to reportGlob`,
        );
      }
      throw err;
    }
  };
}

/**
 * Reduce case-level test results to file-level results.
 *
 * Groups by file (repo-relative path), aggregating status:
 * - fail: if any case in the file failed
 * - pass: if any case passed and none failed
 * - skip: if all cases skipped
 *
 * File attribution:
 * - With reportBaseDir: relative paths are resolved against join(repoRoot, reportBaseDir),
 *   then relativized to repoRoot (e.g., "src/foo.test.ts" with reportBaseDir="packages/server"
 *   becomes "packages/server/src/foo.test.ts"; "../client/src/bar.test.ts" becomes
 *   "packages/client/src/bar.test.ts")
 * - Without reportBaseDir: absolute paths (starting with repoRoot + "/") are relativized;
 *   already-relative paths are kept as-is
 * - If a path resolves to exactly repoRoot, it is skipped (not a file)
 * - If a path resolves outside repoRoot, throws (prevents silent corruption from
 *   `../`-prefixed test IDs that cannot match soll's repo-relative selection)
 * - If reportFormat is "junit" and any result has undefined file, throws
 *   (file attribution is required for soundness comparison)
 *
 * Why reportBaseDir exists: Some test runners (e.g., jest run inside packages/server) emit
 * file paths relative to their working directory, not the repo root. This parameter enables
 * mapping those paths back to repo-relative IDs for soundness comparison.
 *
 * Path utilities: Uses Node's platform-aware path module (corpus is POSIX-only).
 *
 * @param results - Case-level TestResult[] from parseJUnit/parseTap
 * @param repoRoot - Repository root for path relativization
 * @param reportFormat - Optional format hint for validation
 * @param reportBaseDir - Optional repo-relative directory that file paths are resolved against
 * @returns File-level TestResult[] with id=file path, sorted by id
 */
export function reduceToFiles(
  results: TestResult[],
  repoRoot: string,
  reportFormat?: "junit" | "tap",
  reportBaseDir?: string,
): TestResult[] {
  if (reportFormat === "junit") {
    for (const r of results) {
      if (r.file === undefined) {
        throw new Error(
          `File attribution required for junit format, but test ${r.id} has undefined file`,
        );
      }
    }
  }

  const fileMap = new Map<string, { statuses: Set<string>; file: string }>();

  for (const result of results) {
    if (!result.file) continue;

    const base = reportBaseDir ? join(repoRoot, reportBaseDir) : repoRoot;
    const resolved = isAbsolute(result.file) ? result.file : join(base, result.file);
    let rel = relative(repoRoot, resolved);
    if (rel === "") continue;

    if (rel.startsWith("..")) {
      throw new Error(
        `Test file path resolves outside repo root: ${result.file} -> ${resolved} (repoRoot ${repoRoot}${reportBaseDir ? `, reportBaseDir ${reportBaseDir}` : ""}). Check the era's reportBaseDir / the runner's path scheme.`,
      );
    }

    if (!fileMap.has(rel)) {
      fileMap.set(rel, { statuses: new Set(), file: rel });
    }
    fileMap.get(rel)!.statuses.add(result.status);
  }

  const fileResults: TestResult[] = [];
  for (const [filePath, { statuses, file }] of fileMap) {
    let status: TestResult["status"];
    if (statuses.has("fail")) {
      status = "fail";
    } else if (statuses.has("pass")) {
      status = "pass";
    } else {
      status = "skip";
    }

    fileResults.push({ id: filePath, status, file });
  }

  fileResults.sort((a, b) => a.id.localeCompare(b.id));
  return fileResults;
}

/**
 * Normalize raw JUnit-derived test-file ids to the repo-relative testFiles
 * namespace. Some runners emit package-relative paths (e.g. per-package vitest
 * configs) that won't match soll's repo-relative selection. For each raw id:
 *  - if it exactly matches a repo-relative testFile, keep it;
 *  - else if exactly ONE testFile ends with `/${rawId}`, map to that testFile;
 *  - else if MULTIPLE testFiles end with `/${rawId}`, throw (ambiguous id scheme);
 *  - else (no match) keep the raw id unchanged (it will surface as a genuine miss).
 * Returns sorted, deduped ids.
 */
export function normalizeFlipIds(flips: string[], testFiles: string[]): string[] {
  const testFileSet = new Set(testFiles);
  const normalized = new Set<string>();

  for (const rawId of flips) {
    // Exact match
    if (testFileSet.has(rawId)) {
      normalized.add(rawId);
      continue;
    }

    // Suffix match
    const candidates: string[] = [];
    for (const tf of testFiles) {
      if (tf === rawId || tf.endsWith("/" + rawId)) {
        candidates.push(tf);
      }
    }

    if (candidates.length === 0) {
      // No match - keep unchanged
      normalized.add(rawId);
    } else if (candidates.length === 1) {
      // Unique suffix match
      normalized.add(candidates[0]);
    } else {
      // Ambiguous
      throw new Error(
        `Ambiguous flip ID "${rawId}" matches multiple test files: ${candidates.join(", ")}`,
      );
    }
  }

  return Array.from(normalized).sort();
}

/**
 * Replay a single change: run suite at base and head, compute flips, run soll, compare.
 *
 * Algorithm:
 * 1. Checkout baseRef, run suite, parse results, reduce to file-level
 * 2. Checkout headRef, run suite, parse results, reduce to file-level
 * 3. Compute flips between base and head file-level results
 * 4. Enumerate test files via repo.testFileGlob
 * 5. Get changed files via `git diff --name-only baseRef headRef`
 * 6. Run soll selection on changed files
 * 7. Compare selection against flips
 * 8. Build and return ChangeRecord
 *
 * Era resolution: If deps.runSuite is not provided, resolves the test-setup era
 * from the HEAD commit's committer date via resolveSetup, allowing historical
 * commits to replay with their era's suiteCommand/reportGlob/reportFormat. If the
 * git date lookup fails or deps.runSuite is injected, headDateIso is empty and it
 * falls back to the top-level (current) config.
 *
 * Leaves the repo checked out at headRef on success; on failure the repo may be at
 * an intermediate ref — the operator should reset between changes.
 *
 * @param repo - Repository configuration
 * @param repoRoot - Path to repository root on disk
 * @param baseRef - Git ref for baseline (parent commit)
 * @param headRef - Git ref for head (current commit)
 * @param deps - Injectable dependencies for testing
 */
export async function replayChange(
  repo: RepoConfig,
  repoRoot: string,
  baseRef: string,
  headRef: string,
  deps?: ReplayDeps,
): Promise<ChangeRecord> {
  const baseCheckout = spawnSync("git", ["-C", repoRoot, "checkout", "-f", baseRef], {
    stdio: ["ignore", "pipe", "pipe"],
    encoding: "utf8",
  });
  if (baseCheckout.status !== 0) {
    throw new Error(
      `git checkout -f ${baseRef} failed (exit ${baseCheckout.status}): ${baseCheckout.stderr}`,
    );
  }

  const headCheckout = spawnSync("git", ["-C", repoRoot, "checkout", "-f", headRef], {
    stdio: ["ignore", "pipe", "pipe"],
    encoding: "utf8",
  });
  if (headCheckout.status !== 0) {
    throw new Error(
      `git checkout -f ${headRef} failed (exit ${headCheckout.status}): ${headCheckout.stderr}`,
    );
  }

  let headDateIso = "";
  // Skip era resolution when runSuite is injected (test fixtures don't need date lookup)
  if (!deps?.runSuite) {
    const dateResult = spawnSync("git", ["-C", repoRoot, "show", "-s", "--format=%cI", headRef], {
      stdio: ["ignore", "pipe", "pipe"],
      encoding: "utf8",
    });
    if (dateResult.status === 0) {
      headDateIso = dateResult.stdout.trim();
    }
  }

  const setup = headDateIso
    ? resolveSetup(repo, headDateIso)
    : {
        suiteCommand: repo.suiteCommand,
        reportGlob: repo.reportGlob,
        testFileGlob: repo.testFileGlob,
        reportFormat: repo.reportFormat,
      };

  const runSuite = deps?.runSuite ?? defaultRunSuite(repoRoot, setup.reportGlob);
  const parser = setup.reportFormat === "junit" ? parseJUnit : parseTap;

  spawnSync("git", ["-C", repoRoot, "checkout", "-f", baseRef], {
    stdio: ["ignore", "pipe", "pipe"],
    encoding: "utf8",
  });

  const baseReport = runSuite(repoRoot, setup.suiteCommand);
  const baseResults = parser(baseReport.report);
  const baseFiles = reduceToFiles(baseResults, repoRoot, setup.reportFormat, setup.reportBaseDir);

  spawnSync("git", ["-C", repoRoot, "checkout", "-f", headRef], {
    stdio: ["ignore", "pipe", "pipe"],
    encoding: "utf8",
  });

  const headReport = runSuite(repoRoot, setup.suiteCommand);
  const headResults = parser(headReport.report);
  const headFiles = reduceToFiles(headResults, repoRoot, setup.reportFormat, setup.reportBaseDir);

  const computedFlips = computeFlips(baseFiles, headFiles);

  const testFileGlob = new Bun.Glob(setup.testFileGlob);
  const allTestFiles = Array.from(testFileGlob.scanSync({ cwd: repoRoot })).sort();

  const normalizedFlips = normalizeFlipIds(computedFlips, allTestFiles);

  /**
   * Apply quarantine filter to maintain universe alignment.
   *
   * Quarantined files are excluded from BOTH testFiles (which determines
   * totalTests and is passed to selectTests) AND flips. This ensures that
   * nondeterministic test files don't pollute the soundness comparison:
   * a quarantined file can never be a flip, can never be selected, and
   * doesn't contribute to the test universe size.
   */
  const quarantineSet = new Set(deps?.quarantine ?? []);
  const testFiles = allTestFiles.filter((f) => !quarantineSet.has(f));
  const flips = normalizedFlips.filter((f) => !quarantineSet.has(f));

  const diffResult = spawnSync("git", ["-C", repoRoot, "diff", "--name-only", baseRef, headRef], {
    stdio: ["ignore", "pipe", "pipe"],
    encoding: "utf8",
  });
  if (diffResult.status !== 0) {
    throw new Error(
      `git diff --name-only ${baseRef} ${headRef} failed (exit ${diffResult.status}): ${diffResult.stderr}`,
    );
  }

  const changedFiles = diffResult.stdout
    .split("\n")
    .map((l) => l.trim())
    .filter((l) => l.length > 0);

  const selected = await selectTests({
    repoRoot,
    changedFiles,
    testFiles,
    sollBin: deps?.sollBin,
  });

  const comparison = compareSelection({
    selected,
    flips,
    totalTests: testFiles.length,
  });

  return {
    repo: repo.name,
    changeId: headRef,
    source: "replay",
    selected,
    flips,
    totalTests: testFiles.length,
    sound: comparison.sound,
    misses: comparison.misses,
    prunedFraction: comparison.prunedFraction,
  };
}
