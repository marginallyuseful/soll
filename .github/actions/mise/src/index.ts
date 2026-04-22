import * as core from "@actions/core";
import * as exec from "@actions/exec";
import { existsSync } from "fs";
import { join } from "path";

const HOME = process.env["HOME"] ?? "/root";

/** Mise data directory — where tool installations and shims live.
 * Uses ~/mise-cache so stickydisk can mount a simple top-level path. */
const MISE_DATA_DIR = join(HOME, "mise-cache");

/** Directory where the mise binary itself lives — inside the data dir so
 * a single cache entry covers both mise and its tool installations. */
const MISE_INSTALL_DIR = join(MISE_DATA_DIR, "bin");

/** Mise shims directory — added to PATH so installed tools are callable. */
const MISE_SHIMS_DIR = join(MISE_DATA_DIR, "shims");

/** Place RUSTUP_HOME inside the mise data dir so rustup toolchains are
 * covered by the same cache as mise itself. */
const RUSTUP_HOME = join(MISE_DATA_DIR, "rustup");

async function run(): Promise<void> {
  // 1. Install mise binary (may already exist from stickydisk)
  const cached = await installMise();

  // 2. Run mise install — installs all tools from project config.
  //    No-op when tools are already present from stickydisk cache.
  await runMise(["install"]);

  // 3. Add shims to PATH
  addToPath();

  // 4. Output whether the cache was hit so the caller can skip commit
  core.setOutput("cache-hit", cached ? "true" : "false");
}

/** Install mise via the official installer script.
 * @returns true if the binary was already present (cache hit). */
async function installMise(): Promise<boolean> {
  if (existsSync(join(MISE_INSTALL_DIR, "mise"))) {
    core.info("mise binary already present, skipping install");
    return true;
  }
  core.info("Installing mise...");
  await exec.exec("bash", ["-c", "curl -fsSL https://mise.jdx.dev/install.sh | bash"], {
    env: { ...process.env, MISE_INSTALL_PATH: join(MISE_INSTALL_DIR, "mise"), RUSTUP_HOME },
  });
  return false;
}

/** Run a mise command using the full binary path. */
async function runMise(args: string[]): Promise<void> {
  const miseBin = join(MISE_INSTALL_DIR, "mise");
  await exec.exec(miseBin, args, {
    env: {
      ...process.env,
      MISE_DATA_DIR,
      MISE_YES: "1",
      MISE_LOG_LEVEL: process.env["MISE_LOG_LEVEL"] ?? "info",
      MISE_TRUSTED_CONFIG_PATHS: process.env["GITHUB_WORKSPACE"] ?? "",
      RUSTUP_HOME,
    },
  });
}

/** Add mise bin and shims directories to PATH, and export RUSTUP_HOME so
 * subsequent workflow steps find the cached toolchain. */
function addToPath(): void {
  core.addPath(MISE_INSTALL_DIR);
  core.addPath(MISE_SHIMS_DIR);
  core.exportVariable("MISE_DATA_DIR", MISE_DATA_DIR);
  core.exportVariable("RUSTUP_HOME", RUSTUP_HOME);
}

run().catch((err) => core.setFailed(err instanceof Error ? err.message : String(err)));
