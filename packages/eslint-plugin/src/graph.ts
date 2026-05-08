/**
 * Module-scoped graph access for the ESLint plugin.
 *
 * The Soll napi instance is reused across rule invocations so napi-side
 * state stays warm. The JS-side view of the graph is *not* cached — every
 * call to `getEntryForFile` re-invokes `getFileEntries([rel])` so lint
 * results reflect the file's current on-disk content.
 *
 * Uses `getFileEntries` rather than `getGraph` because the rule only
 * needs one entry at a time and never reads `annotations`. Skipping the
 * full-graph napi conversion + annotation decode drops per-call cost
 * from ~5.8ms to ~1.1ms on a typical workspace.
 */

import { dirname } from "node:path";
import { Soll, getGitRoot, type FileEntry, type SollInstance } from "@marginallyuseful/soll-native";

type State = {
  root: string;
  instance: SollInstance;
};

let state: State | null = null;

/**
 * Returns the soll graph entry for an absolute file path, or `null` when
 * the file is outside any reachable workspace root or soll has no record
 * of it.
 *
 * Always calls `getFileEntries([rel])` so the returned entry reflects
 * the file's current on-disk content (extras handling on the Rust side
 * triggers a rebuild for files that aren't yet tracked).
 */
export function getEntryForFile(absPath: string): FileEntry | null {
  let root: string;
  try {
    root = getGitRoot(dirname(absPath));
  } catch {
    return null;
  }

  if (!state || state.root !== root) {
    state = { root, instance: new Soll({ root, include: [] }) };
  }

  const rel = toRootRelative(absPath, root);
  if (rel === null) return null;

  const [entry] = state.instance.getFileEntries([rel]);
  return entry ?? null;
}

/**
 * Test-only: drop the cached instance so each test starts fresh.
 */
export function _resetState(): void {
  state = null;
}

function toRootRelative(absPath: string, root: string): string | null {
  const normRoot = root.split("\\").join("/");
  const norm = absPath.split("\\").join("/");
  if (norm === normRoot) return "";
  if (!norm.startsWith(normRoot + "/")) return null;
  return norm.slice(normRoot.length + 1);
}
