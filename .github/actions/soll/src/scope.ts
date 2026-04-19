/** A single file entry in the soll affected output. */
export interface AffectedFileEntry {
  path: string;
  annotations: Record<string, unknown>;
  reason?: string;
  via?: string[];
}

/**
 * Derive the job `needs` graph from `gha.job` annotations on affected files.
 *
 * Each virtual job node in soll's output carries a `gha.job` annotation with
 * `jobKey` and `needs` fields. This function walks all entries and reconstructs
 * the dependency graph so `expandNeeds` can trace backwards.
 */
export function deriveNeedsGraph(
  entries: readonly AffectedFileEntry[],
): Record<string, string[]> {
  const graph: Record<string, string[]> = {};

  for (const entry of entries) {
    const info = entry.annotations?.["gha.job"] as
      | { jobKey: string; needs?: string[] }
      | undefined;
    if (info == null) continue;
    graph[info.jobKey] = info.needs ?? [];
  }

  return graph;
}

/**
 * Expand a set of jobs by adding all their transitive `needs` dependencies.
 * If check-packages must run, build-napi is added because check-packages
 * depends on its artifact. Without this, GitHub Actions would skip
 * check-packages when its `needs` job was skipped.
 */
export function expandNeeds(
  jobs: Set<string>,
  needsGraph: Readonly<Record<string, readonly string[]>>,
): Set<string> {
  const result = new Set(jobs);
  const queue = [...jobs];
  while (queue.length > 0) {
    const job = queue.pop()!;
    for (const dep of needsGraph[job] ?? []) {
      if (!result.has(dep)) {
        result.add(dep);
        queue.push(dep);
      }
    }
  }
  return result;
}

/**
 * Collect the set of affected CI job keys from `gha.job` annotations,
 * then expand with backwards `needs` tracing so dependencies also run.
 *
 * This function is intentionally workload-agnostic — it only reads annotations
 * that the soll graph produces and traces the needs graph. Consumer jobs decide
 * whether to run based on the returned job set and the affected file list.
 */
export function collectAffectedJobs(
  allFiles: readonly AffectedFileEntry[],
  needsGraph: Readonly<Record<string, readonly string[]>>,
): string[] {
  const directJobs = new Set<string>();

  for (const f of allFiles) {
    const info = f.annotations?.["gha.job"] as
      | { jobKey: string }
      | undefined;
    if (info != null) {
      directJobs.add(info.jobKey);
    }
  }

  const allJobs = expandNeeds(directJobs, needsGraph);
  return [...allJobs].sort();
}
