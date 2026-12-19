/**
 * Soll selection adapter (SHADOW-005).
 *
 * This is the ONLY place in the shadow harness that talks to soll.
 * The validation must be independent of soll internals — soll is a black box.
 *
 * Test-id scheme: The selected test id for a test file is its repo-relative path.
 * This id scheme MUST match what SHADOW-008's replay uses.
 *
 * Loud failure: selectTests fails loudly on soll error or envelope.ok === false.
 * A silent empty selection would falsely look like maximal pruning AND could mask
 * under-selection (the soundness bug we're hunting).
 */

import { spawnSync } from "node:child_process";

/**
 * Soll affected envelope shape (from scripts/affected.ts).
 */
interface AffectedFile {
  path: string;
  annotations?: Record<string, unknown>;
}

interface AffectedData {
  files: AffectedFile[];
  changedFiles: AffectedFile[];
  changedPackages: string[];
  nodeCount: number;
  edgeCount: number;
}

interface AffectedEnvelope {
  ok: boolean;
  data: AffectedData;
  errors?: unknown[];
}

/**
 * Pure mapper: intersect affected file paths with the repo's known test files.
 *
 * Returns the intersection — test files (by repo-relative path) that appear in
 * the affected set. Result is sorted and deduped. Non-test affected paths are dropped.
 *
 * The selected test id == the repo-relative test file path (this id scheme must
 * match what SHADOW-008's replay uses, so keep it the plain path).
 *
 * Uses a Set of testFiles for efficient O(1) membership check.
 */
export function mapAffectedToTests(affectedPaths: string[], testFiles: string[]): string[] {
  const testSet = new Set(testFiles);
  const intersection = affectedPaths.filter((path) => testSet.has(path));

  // Sort and dedupe
  const unique = Array.from(new Set(intersection));
  unique.sort();

  return unique;
}

/**
 * Run soll affected and map its output to the selected test-id set.
 *
 * 1. Invokes `<sollBin> affected --task test --changed <changedFiles...>` with cwd=repoRoot
 *    (soll emits the JSON envelope by default)
 * 2. Parses the stdout as a soll envelope
 * 3. Extracts data.files[].path
 * 4. Calls mapAffectedToTests to intersect with testFiles
 *
 * sollBin defaults to args.sollBin ?? process.env.SOLL_BIN ?? "soll".
 *
 * Fails loudly on:
 * - Non-zero exit code
 * - envelope.ok === false
 * - JSON parse error
 *
 * A silent empty selection would falsely look like maximal pruning AND could
 * mask under-selection (the soundness bug we're hunting).
 */
export async function selectTests(args: {
  repoRoot: string;
  changedFiles: string[];
  testFiles: string[];
  sollBin?: string;
}): Promise<string[]> {
  // Empty changed set → no selection. Don't invoke soll with bare --changed (would
  // fall back to git discovery and return wrong results).
  if (args.changedFiles.length === 0) {
    return [];
  }

  const sollBin = args.sollBin ?? process.env.SOLL_BIN ?? "soll";
  const sollArgs = ["affected", "--task", "test", "--changed", ...args.changedFiles];

  const result = spawnSync(sollBin, sollArgs, {
    cwd: args.repoRoot,
    stdio: ["ignore", "pipe", "pipe"],
    encoding: "utf8",
  });

  if (result.status !== 0) {
    const stderr = result.stderr || "(no stderr)";
    throw new Error(`soll affected failed (exit ${result.status}): ${stderr}`);
  }

  let envelope: AffectedEnvelope;
  try {
    envelope = JSON.parse(result.stdout) as AffectedEnvelope;
  } catch (e) {
    throw new Error(`Failed to parse soll output as JSON: ${(e as Error).message}`);
  }

  if (!envelope.ok) {
    const errors = envelope.errors ? JSON.stringify(envelope.errors) : "unknown";
    throw new Error(`soll returned ok=false: ${errors}`);
  }

  const affectedPaths = envelope.data.files.map((f) => f.path);
  return mapAffectedToTests(affectedPaths, args.testFiles);
}
