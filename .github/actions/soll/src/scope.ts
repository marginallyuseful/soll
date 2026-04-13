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
 * CI job dependency graph — maps each job to its direct `needs`.
 * Must mirror the `needs:` declarations in ci.yml.
 * `scope` is omitted because it always runs and has no scope output.
 */
const NEEDS_GRAPH: Record<string, string[]> = {
  "build-cli": [],
  "build-napi": [],
  "check-packages": ["build-napi"],
  "publish-npm": ["build-napi", "check-packages"],
  "publish-homebrew": ["build-cli"],
};

/**
 * Path-prefix rules that map affected file paths to directly-triggered CI jobs.
 * Evaluated against both affected files (transitive dependents) and changed files.
 */
const PATH_JOB_RULES: ReadonlyArray<[prefix: string, job: string]> = [
  ["crates/cli/", "build-cli"],
  ["crates/napi/", "build-napi"],
  ["packages/", "check-packages"],
];

/**
 * Expand a set of jobs by adding all their transitive `needs` dependencies.
 * If check-packages must run, build-napi is added because check-packages
 * depends on its artifact. Without this, GitHub Actions would skip
 * check-packages when its `needs` job was skipped.
 */
export function expandNeeds(jobs: Set<string>): Set<string> {
  const result = new Set(jobs);
  const queue = [...jobs];
  while (queue.length > 0) {
    const job = queue.pop()!;
    for (const dep of NEEDS_GRAPH[job] ?? []) {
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
): ScopeOutputs {
  // Cargo.lock changes affect all Rust builds
  if (changedFiles.some((f) => f.path === "Cargo.lock")) {
    return { buildCli: true, buildNapi: true, updateHomebrew: true, publishNpm: true };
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
  const allJobs = expandNeeds(directJobs);

  // Phase 3: Map to scope outputs
  const buildCli = allJobs.has("build-cli");
  const buildNapi = allJobs.has("build-napi");

  return {
    buildCli,
    buildNapi,
    // Forward propagation: publish when the corresponding artifact is rebuilt
    updateHomebrew: buildCli || allJobs.has("publish-homebrew") || allJobs.has("update-homebrew"),
    publishNpm: buildNapi || allJobs.has("publish-npm") || allJobs.has("check-packages"),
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
