import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as cache from "@actions/cache";
import * as crypto from "crypto";
import * as fs from "fs";

const CACHE_KEY_PREFIX = "soll-binary-";
const INSTALL_ROOT = `${process.env.HOME ?? "/home/runner"}/.local`;
const BINARY_PATH = `${INSTALL_ROOT}/bin/soll`;

/** A single file entry in the soll affected output. */
export interface AffectedFileEntry {
  path: string;
  annotations: Record<string, unknown>;
  reason?: string;
  via?: string[];
}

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

/** A diagnostic entry from the soll JSON errors array. */
interface SollDiagnostic {
  code: string;
  message: string;
  file?: string;
}

/** Emit soll diagnostics as GitHub Actions warnings. */
export function emitDiagnostics(errors: SollDiagnostic[]): void {
  for (const diag of errors) {
    if (diag.code === "DIAGNOSTIC") {
      core.warning(diag.message, diag.file ? { file: diag.file } : undefined);
    }
  }
}

/** Run soll affected --base and return the affected + changed file lists, or null on failure. */
async function runSollAffected(
  sollPath: string,
  baseRef: string,
): Promise<{
  affectedFiles: AffectedFileEntry[];
  changedFiles: AffectedFileEntry[];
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
    const errors: SollDiagnostic[] = result.errors ?? [];
    emitDiagnostics(errors);
    return {
      affectedFiles: result.data?.files ?? [],
      changedFiles: result.data?.changedFiles ?? [],
    };
  } catch {
    core.warning("Failed to parse soll output — treating all as affected");
    return null;
  }
}

/**
 * Extract affected CI job keys from `gha.affected_jobs` annotations on workflow files.
 *
 * The soll CLI annotates each affected workflow file with the set of jobs that are
 * affected by the change. This function collects and deduplicates those job names
 * across all workflow files in the affected set.
 */
export function extractAffectedJobs(affectedFiles: readonly AffectedFileEntry[]): string[] {
  const jobs = new Set<string>();
  for (const f of affectedFiles) {
    const affected = f.annotations?.["gha.affected_jobs"];
    if (Array.isArray(affected)) {
      for (const job of affected) {
        if (typeof job === "string") {
          jobs.add(job);
        }
      }
    }
  }
  return [...jobs].sort();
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

    const { affectedFiles, changedFiles } = result;
    core.info(`Affected files: ${affectedFiles.length}, Changed files: ${changedFiles.length}`);

    const affectedJobs = extractAffectedJobs(affectedFiles);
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
