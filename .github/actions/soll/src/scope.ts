/** A single file entry in the soll affected output. */
export interface AffectedFileEntry {
  path: string;
  annotations: Record<string, unknown>;
  reason?: string;
  via?: string[];
}

/** Outputs from scope analysis — which artifact groups need work. */
export interface ScopeOutputs {
  buildCli: boolean;
  buildNapi: boolean;
  updateHomebrew: boolean;
  publishNpm: boolean;
}

/**
 * Determine which artifact groups need rebuilding based on affected and changed files.
 *
 * Uses three layers:
 * 1. Force-all for Cargo.lock changes (lockfile affects all Rust builds)
 * 2. Annotation-based CI job detection (gha.job annotations from soll graph)
 * 3. Path-prefix rules for source-to-job mapping (crates/cli/ → buildCli)
 */
export function determineScope(
  affectedFiles: readonly AffectedFileEntry[],
  changedFiles: readonly AffectedFileEntry[],
): ScopeOutputs {
  const forceAll = changedFiles.some((f) => f.path === "Cargo.lock");

  if (forceAll) {
    return {
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    };
  }

  const allFiles = dedup([...affectedFiles, ...changedFiles]);

  // CI job detection via gha.job annotations
  const affectedJobs = new Set(
    allFiles
      .filter((f) => f.annotations?.["gha.job"] != null)
      .map((f) => (f.annotations["gha.job"] as { jobKey: string }).jobKey),
  );

  // Source-to-job mapping via path prefixes
  const cliAffected = affectedFiles.some((f) => f.path.startsWith("crates/cli/"));
  const napiAffected = affectedFiles.some((f) => f.path.startsWith("crates/napi/"));

  const buildCli = cliAffected || affectedJobs.has("build-cli");
  const buildNapi = napiAffected || affectedJobs.has("build-napi");

  return {
    buildCli,
    buildNapi,
    updateHomebrew: buildCli || affectedJobs.has("publish-homebrew") || affectedJobs.has("update-homebrew"),
    publishNpm: buildNapi || affectedJobs.has("publish-npm") || affectedJobs.has("check-packages"),
  };
}

function dedup(entries: AffectedFileEntry[]): AffectedFileEntry[] {
  const seen = new Set<string>();
  return entries.filter((e) => {
    if (seen.has(e.path)) return false;
    seen.add(e.path);
    return true;
  });
}
