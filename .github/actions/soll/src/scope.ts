/** A single file entry in the soll affected output. */
export interface AffectedFileEntry {
  path: string;
  annotations: Record<string, unknown>;
  reason?: string;
  via?: string[];
}

/** Outputs from scope analysis — which artifact groups need work. */
export interface ScopeOutputs {
  checkCrates: boolean;
  buildCli: boolean;
  buildNapi: boolean;
  updateHomebrew: boolean;
  publishNpm: boolean;
  deploySite: boolean;
}

/**
 * Path-prefix rules that map affected file paths to directly-triggered CI jobs.
 * Evaluated against both affected files (transitive dependents) and changed files.
 */
const PATH_JOB_RULES: ReadonlyArray<[prefix: string, job: string]> = [
  ["crates/", "check-crates"],
  ["crates/cli/", "build-cli"],
  ["crates/napi/", "build-napi"],
  ["packages/", "check-packages"],
  ["sites/landing/", "deploy-site"],
];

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
 * Determine which artifact groups need rebuilding based on affected and changed files.
 *
 * Three phases:
 * 1. Collect directly triggered jobs from gha.job annotations and path-prefix rules
 * 2. Expand with backwards `needs` tracing (dependencies must also run)
 * 3. Map the final job set to scope outputs, with forward propagation for publish jobs
 */
export function determineScope(
  affectedFiles: readonly AffectedFileEntry[],
  changedFiles: readonly AffectedFileEntry[],
  needsGraph: Readonly<Record<string, readonly string[]>>,
): ScopeOutputs {
  // Cargo.lock changes affect all Rust builds
  if (changedFiles.some((f) => f.path === "Cargo.lock")) {
    return { checkCrates: true, buildCli: true, buildNapi: true, updateHomebrew: true, publishNpm: true, deploySite: false };
  }

  const allFiles = dedup([...affectedFiles, ...changedFiles]);

  // Phase 1: Collect directly triggered jobs
  const directJobs = new Set<string>();

  for (const f of allFiles) {
    // Annotation-based: soll graph produces gha.job annotations for workflow virtual nodes
    if (f.annotations?.["gha.job"] != null) {
      directJobs.add((f.annotations["gha.job"] as { jobKey: string }).jobKey);
    }
    // Path-prefix: source file location implies which job cares about it
    for (const [prefix, job] of PATH_JOB_RULES) {
      if (f.path.startsWith(prefix)) {
        directJobs.add(job);
      }
    }
  }

  // Phase 2: Backwards needs tracing — if a job must run, its dependencies must too
  const allJobs = expandNeeds(directJobs, needsGraph);

  // Phase 3: Map to scope outputs
  const checkCrates = allJobs.has("check-crates");
  const buildCli = allJobs.has("build-cli");
  const buildNapi = allJobs.has("build-napi");

  return {
    checkCrates,
    buildCli,
    buildNapi,
    // Forward propagation: publish when the corresponding artifact is rebuilt
    updateHomebrew: buildCli || allJobs.has("publish-homebrew") || allJobs.has("update-homebrew"),
    publishNpm: buildNapi || allJobs.has("publish-npm") || allJobs.has("check-packages"),
    deploySite: allJobs.has("deploy-site"),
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
