import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as cache from "@actions/cache";
import { determineScope } from "./scope";

const CACHE_KEY_PREFIX = "soll-binary-";
const INSTALL_ROOT =
  `${process.env.HOME ?? "/home/runner"}/.local`;
const BINARY_PATH = `${INSTALL_ROOT}/bin/soll`;

/** Restore cached soll binary, falling back to cargo install. */
async function bootstrapSoll(): Promise<string> {
  const cacheKey = `${CACHE_KEY_PREFIX}${process.env.GITHUB_SHA}`;
  const restoreKeys = [CACHE_KEY_PREFIX];
  const hit = await cache.restoreCache([BINARY_PATH], cacheKey, restoreKeys);

  if (hit) {
    core.info(`Restored soll binary from cache: ${hit}`);
    return BINARY_PATH;
  }

  core.info("Cache miss — building soll from source (debug)");
  await exec.exec("cargo", [
    "install",
    "--path",
    "crates/cli",
    "--bin",
    "soll",
    "--root",
    INSTALL_ROOT,
    "--debug",
  ]);

  try {
    await cache.saveCache([BINARY_PATH], cacheKey);
    core.info("Saved soll binary to cache");
  } catch (e) {
    core.warning(`Failed to save cache: ${e}`);
  }

  return BINARY_PATH;
}

/** Get list of changed files from git diff. */
async function getChangedFiles(baseRef: string): Promise<string[]> {
  let output = "";
  await exec.exec("git", ["diff", "--name-only", `${baseRef}...HEAD`], {
    listeners: { stdout: (data) => (output += data.toString()) },
  });
  return output.trim().split("\n").filter(Boolean);
}

/** Run soll affected and return the affected file list. */
async function getAffectedFiles(
  sollPath: string,
  changedFiles: string[],
): Promise<string[]> {
  if (changedFiles.length === 0) return [];

  let output = "";
  try {
    await exec.exec(sollPath, ["affected", "--changed", ...changedFiles], {
      listeners: { stdout: (data) => (output += data.toString()) },
    });
  } catch {
    core.warning("soll affected failed — treating all files as affected");
    return changedFiles;
  }

  try {
    const result = JSON.parse(output);
    return result.data?.files ?? [];
  } catch {
    core.warning("Failed to parse soll output — treating changed as affected");
    return changedFiles;
  }
}

async function run(): Promise<void> {
  try {
    const forceAll = core.getBooleanInput("force-all");
    const baseRef = core.getInput("base-ref", { required: true });

    if (forceAll) {
      core.info("force-all enabled — building everything");
      core.setOutput("build-cli", true);
      core.setOutput("build-napi", true);
      core.setOutput("update-homebrew", true);
      core.setOutput("publish-npm", true);
      return;
    }

    const sollPath = await bootstrapSoll();
    const changedFiles = await getChangedFiles(baseRef);
    core.info(`Changed files: ${changedFiles.length}`);

    const affectedFiles = await getAffectedFiles(sollPath, changedFiles);
    core.info(`Affected files: ${affectedFiles.length}`);

    const scope = determineScope(affectedFiles, changedFiles);
    core.setOutput("build-cli", scope.buildCli);
    core.setOutput("build-napi", scope.buildNapi);
    core.setOutput("update-homebrew", scope.updateHomebrew);
    core.setOutput("publish-npm", scope.publishNpm);

    core.info(
      `Scope: cli=${scope.buildCli} napi=${scope.buildNapi} homebrew=${scope.updateHomebrew} npm=${scope.publishNpm}`,
    );
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();
