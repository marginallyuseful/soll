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
 * Uses two layers:
 * 1. Soll `affected` output (transitive Rust source deps) — `affectedFiles`
 * 2. Path-prefix rules for CI infrastructure — applied to the union of `affectedFiles` + `changedFiles`
 */
export function determineScope(
  affectedFiles: readonly string[],
  changedFiles: readonly string[],
): ScopeOutputs {
  const allFiles = [...new Set([...affectedFiles, ...changedFiles])];

  const forceAll = changedFiles.some(
    (f) => f.startsWith(".github/workflows/") || f === "Cargo.lock",
  );

  if (forceAll) {
    return {
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    };
  }

  const cliAffected = affectedFiles.some((f) => f.startsWith("crates/cli/"));
  const napiAffected = affectedFiles.some((f) => f.startsWith("crates/napi/"));

  const cliInfraChanged = allFiles.some(
    (f) =>
      f.startsWith(".github/actions/build-cli/") ||
      f.startsWith(".github/actions/soll/"),
  );
  const napiInfraChanged = allFiles.some((f) =>
    f.startsWith(".github/actions/build-napi/"),
  );
  const homebrewInfraChanged = allFiles.some((f) =>
    f.startsWith(".github/actions/publish-homebrew/"),
  );
  const npmInfraChanged = allFiles.some((f) =>
    f.startsWith(".github/actions/publish-npm/"),
  );

  const buildCli = cliAffected || cliInfraChanged;
  const buildNapi = napiAffected || napiInfraChanged;

  return {
    buildCli,
    buildNapi,
    updateHomebrew: buildCli || homebrewInfraChanged,
    publishNpm: buildNapi || npmInfraChanged,
  };
}
