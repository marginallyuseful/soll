import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as cache from "@actions/cache";
import * as crypto from "crypto";
import * as fs from "fs";
import { collectAffectedJobs, deriveNeedsGraph, type AffectedFileEntry } from "./scope";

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

/**
 * Filter virtual nodes to only those whose base file path appears in the affected set.
 *
 * Virtual node paths follow the pattern "file#fragment" (e.g. ".github/workflows/ci.yml#check-crates").
 * A virtual node is included when either the full path or the base path (before `#`) is in `affectedPaths`.
 */
export function filterAffectedVirtualNodes(
  virtualNodes: readonly AffectedFileEntry[],
  affectedFiles: readonly AffectedFileEntry[],
): AffectedFileEntry[] {
  const affectedPathSet = new Set(affectedFiles.map((f) => f.path));
  return virtualNodes.filter((v) => {
    const basePath = v.path.split("#")[0];
    return affectedPathSet.has(basePath) || affectedPathSet.has(v.path);
  });
}

/** Set the three generic scope outputs. */
function setGenericOutputs(
  affectedFiles: string[],
  changedFiles: string[],
  affectedJobs: string[],
): void {
  core.setOutput("affected-files", JSON.stringify(affectedFiles));
  core.setOutput("changed-files", JSON.stringify(changedFiles));
  core.setOutput("affected-jobs", JSON.stringify(affectedJobs));
}

async function run(): Promise<void> {
  try {
    const forceAll = core.getBooleanInput("force-all");
    const baseRef = core.getInput("base-ref", { required: true });

    if (forceAll) {
      core.info("force-all enabled — all jobs affected");
      setGenericOutputs([], [], ["*"]);
      return;
    }

    const sollPath = await bootstrapSoll();
    const result = await runSollAffected(sollPath, baseRef);

    if (result === null) {
      core.info("Falling back — all jobs affected");
      setGenericOutputs([], [], ["*"]);
      return;
    }

    const { affectedFiles, changedFiles, virtualNodes } = result;
    core.info(`Affected files: ${affectedFiles.length}, Changed files: ${changedFiles.length}`);

    const affectedVirtual = filterAffectedVirtualNodes(virtualNodes, affectedFiles);

    const allEntries = [...affectedFiles, ...changedFiles, ...affectedVirtual];
    const needsGraph = deriveNeedsGraph(allEntries);
    core.debug(`Needs graph: ${JSON.stringify(needsGraph)}`);

    const affectedJobs = collectAffectedJobs(allEntries, needsGraph);
    const affectedPaths = affectedFiles.map((f) => f.path);
    const changedPaths = changedFiles.map((f) => f.path);

    setGenericOutputs(affectedPaths, changedPaths, affectedJobs);

    core.info(`Affected jobs: ${affectedJobs.join(", ") || "(none)"}`);
    core.info(`Affected files: ${affectedPaths.length}, Changed files: ${changedPaths.length}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();
