import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as cache from "@actions/cache";
import * as crypto from "crypto";
import * as fs from "fs";
import * as path from "path";
import { parse as parseYaml } from "yaml";
import { determineScope, type AffectedFileEntry } from "./scope";

const CACHE_KEY_PREFIX = "soll-binary-";
const INSTALL_ROOT =
  `${process.env.HOME ?? "/home/runner"}/.local`;
const BINARY_PATH = `${INSTALL_ROOT}/bin/soll`;

/** Hash Cargo.lock to detect dependency/source changes that require a fresh build. */
function lockfileHash(): string {
  try {
    const content = fs.readFileSync("Cargo.lock");
    return crypto.createHash("sha256").update(content).digest("hex").slice(0, 16);
  } catch {
    return "no-lockfile";
  }
}

/** Restore cached soll binary, falling back to cargo install. */
async function bootstrapSoll(): Promise<string> {
  const hash = lockfileHash();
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

/**
 * Parse the `needs` graph from all workflow YAML files in `.github/workflows/`.
 * Returns a map from job key to its direct dependency job keys.
 */
function parseNeedsGraph(): Record<string, string[]> {
  const graph: Record<string, string[]> = {};
  const workflowDir = ".github/workflows";

  let files: string[];
  try {
    files = fs.readdirSync(workflowDir).filter((f) => f.endsWith(".yml") || f.endsWith(".yaml"));
  } catch {
    core.warning("Could not read .github/workflows/ — needs graph will be empty");
    return graph;
  }

  for (const file of files) {
    try {
      const content = fs.readFileSync(path.join(workflowDir, file), "utf-8");
      const workflow = parseYaml(content);
      if (!workflow?.jobs) continue;

      for (const [jobKey, job] of Object.entries(workflow.jobs)) {
        const needs = (job as Record<string, unknown>).needs;
        if (needs == null) {
          graph[jobKey] ??= [];
        } else if (typeof needs === "string") {
          graph[jobKey] = [needs];
        } else if (Array.isArray(needs)) {
          graph[jobKey] = needs as string[];
        }
      }
    } catch (e) {
      core.debug(`Failed to parse workflow ${file}: ${e}`);
    }
  }

  return graph;
}

/** Run soll affected --base and return the affected + changed file lists, or null on failure. */
async function runSollAffected(
  sollPath: string,
  baseRef: string,
): Promise<{ affectedFiles: AffectedFileEntry[]; changedFiles: AffectedFileEntry[] } | null> {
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
      core.setOutput("build-cli", true);
      core.setOutput("build-napi", true);
      core.setOutput("update-homebrew", true);
      core.setOutput("publish-npm", true);
      return;
    }

    const sollPath = await bootstrapSoll();
    const result = await runSollAffected(sollPath, baseRef);

    if (result === null) {
      core.info("Falling back to building everything");
      core.setOutput("build-cli", true);
      core.setOutput("build-napi", true);
      core.setOutput("update-homebrew", true);
      core.setOutput("publish-npm", true);
      return;
    }

    const { affectedFiles, changedFiles } = result;
    core.info(`Affected files: ${affectedFiles.length}, Changed files: ${changedFiles.length}`);

    const needsGraph = parseNeedsGraph();
    core.debug(`Needs graph: ${JSON.stringify(needsGraph)}`);

    const scope = determineScope(affectedFiles, changedFiles, needsGraph);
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
