/**
 * Module-scoped graph access for the ESLint plugin.
 *
 * The Soll napi instance is reused across rule invocations so napi-side
 * state stays warm. The JS-side view of the graph is *not* cached — every
 * call to `getEntryForFile` re-invokes `getGraph({ extras })` so lint
 * results reflect the file's current on-disk content.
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
 * Always calls `getGraph({ extras: [rel] })` — see "Why no JS-side cache"
 * in the design doc.
 */
export function getEntryForFile(absPath: string): FileEntry | null {
  let root: string;
  try {
    root = getGitRoot(dirname(absPath));
  } catch {
    return null;
  }

  if (!state || state.root !== root) {
    const rel = toRootRelative(absPath, root);
    if (rel === null) return null;
    state = { root, instance: new Soll({ root, include: [rel] }) };
  }

  const rel = toRootRelative(absPath, root);
  if (rel === null) return null;

  const entries = state.instance.getGraph([rel]);
  return entries.find((e) => e.path === rel) ?? null;
}

/**
 * Returns the workspace root absolute path the cached Soll instance is
 * keyed on, or `null` when no instance has been built yet.
 *
 * Used by the rule to construct autofix output relative to the same root
 * the entry's `to` field is rooted at.
 */
export function currentRoot(): string | null {
  return state?.root ?? null;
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
