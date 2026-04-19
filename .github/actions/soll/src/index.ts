import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as cache from "@actions/cache";
import * as crypto from "crypto";
import * as fs from "fs";
import { determineScope, deriveNeedsGraph, type AffectedFileEntry } from "./scope";

const CACHE_KEY_PREFIX = "soll-binary-";
const INSTALL_ROOT =
  `${process.env.HOME ?? "/home/runner"}/.local`;
const BINARY_PATH = `${INSTALL_ROOT}/bin/soll`;

/** Hash of Cargo.lock + crates/ tree to detect when the soll binary needs rebuilding. */
async function sourceHash(): Promise<string> {
  // git tree hash of crates/ captures all source changes without reading every file.
  let treeHash = "";
  try {
    await exec.exec("git", ["rev-parse", "HEAD:crates"], {
      listeners: { stdout: (data) => (treeHash += data.toString().trim()) },
      silent: true,
    });
  } catch {
    treeHash = "no-tree";
  }

  try {
    const lockContent = fs.readFileSync("Cargo.lock");
    const lockHash = crypto.createHash("sha256").update(lockContent).digest("hex").slice(0, 8);
    return `${lockHash}-${treeHash.slice(0, 8)}`;
  } catch {
    return `no-lockfile-${treeHash.slice(0, 8)}`;
  }
}

/** Restore cached soll binary, falling back to cargo install. */
async function bootstrapSoll(): Promise<string> {
  const hash = await sourceHash();
  const cacheKey = `${CACHE_KEY_PREFIX}${hash}-${process.env.GITHUB_SHA}`;
  const restoreKeys = [`${CACHE_KEY_PREFIX}${hash}-`];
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

/** Run soll affected --base and return the affected + changed file lists, or null on failure. */
async function runSollAffected(
  sollPath: string,
  baseRef: string,
): Promise<{
  affectedFiles: AffectedFileEntry[];
  changedFiles: AffectedFileEntry[];
  virtualNodes: AffectedFileEntry[];
} | null> {
  let output = "";
  try {
    await exec.exec(sollPath, ["affected", "--base", baseRef], {
      listeners: { stdout: (data) => (output += data.toString()) },
    });
  } catch {
    core.warning("soll affected failed — treating all files as affected");
    return null;
  }

  try {
    const result = JSON.parse(output);
    return {
      affectedFiles: result.data?.files ?? [],
      changedFiles: result.data?.changedFiles ?? [],
      virtualNodes: result.data?.virtualNodes ?? [],
    };
  } catch {
    core.warning("Failed to parse soll output — treating all as affected");
    return null;
  }
}

async function run(): Promise<void> {
  try {
    const forceAll = core.getBooleanInput("force-all");
    const baseRef = core.getInput("base-ref", { required: true });

    if (forceAll) {
      core.info("force-all enabled — building everything");
      core.setOutput("check-crates", true);
      core.setOutput("build-cli", true);
      core.setOutput("build-napi", true);
      core.setOutput("update-homebrew", true);
      core.setOutput("publish-npm", true);
      core.setOutput("deploy-site", true);
      core.setOutput("affected-files", "[]");
      return;
    }

    const sollPath = await bootstrapSoll();
    const result = await runSollAffected(sollPath, baseRef);

    if (result === null) {
      core.info("Falling back to building everything");
      core.setOutput("check-crates", true);
      core.setOutput("build-cli", true);
      core.setOutput("build-napi", true);
      core.setOutput("update-homebrew", true);
      core.setOutput("publish-npm", true);
      core.setOutput("deploy-site", true);
      core.setOutput("affected-files", "[]");
      return;
    }

    const { affectedFiles, changedFiles, virtualNodes } = result;
    core.info(`Affected files: ${affectedFiles.length}, Changed files: ${changedFiles.length}`);

    const needsGraph = deriveNeedsGraph([...affectedFiles, ...changedFiles, ...virtualNodes]);
    core.debug(`Needs graph: ${JSON.stringify(needsGraph)}`);

    const scope = determineScope(affectedFiles, changedFiles, needsGraph);
    core.setOutput("check-crates", scope.checkCrates);
    core.setOutput("build-cli", scope.buildCli);
    core.setOutput("build-napi", scope.buildNapi);
    core.setOutput("update-homebrew", scope.updateHomebrew);
    core.setOutput("publish-npm", scope.publishNpm);
    core.setOutput("deploy-site", scope.deploySite);

    const affectedPaths = JSON.stringify(affectedFiles.map((f) => f.path));
    core.setOutput("affected-files", affectedPaths);

    core.info(
      `Scope: crates=${scope.checkCrates} cli=${scope.buildCli} napi=${scope.buildNapi} homebrew=${scope.updateHomebrew} npm=${scope.publishNpm} site=${scope.deploySite}`,
    );
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();
