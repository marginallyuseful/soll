import * as core from "@actions/core";
import * as exec from "@actions/exec";
import { existsSync } from "fs";
import { join } from "path";

const HOME = process.env["HOME"] ?? "/root";

/** Mise data directory — where tool installations and shims live.
 * The stickydisk cache in CI covers this directory, so we install the mise
 * binary here too (under `bin/`) so it survives across runs. */
const MISE_DATA_DIR = process.env["MISE_DATA_DIR"] ?? join(HOME, ".local/share/mise");

/** Directory where the mise binary itself lives — inside the data dir so the
 * stickydisk cache covers it alongside tool installations. */
const MISE_INSTALL_DIR = join(MISE_DATA_DIR, "bin");

/** Mise shims directory — added to PATH so installed tools are callable. */
const MISE_SHIMS_DIR = join(MISE_DATA_DIR, "shims");

/** Place RUSTUP_HOME inside the mise data dir so rustup toolchains are
 * covered by the same stickydisk cache as mise itself. */
const RUSTUP_HOME = join(MISE_DATA_DIR, "rustup");

async function run(): Promise<void> {
  const installArgs = core.getInput("install_args");

  // 1. Install mise binary (may already exist from stickydisk)
  await installMise();

  // 2. Run mise install
  const args = ["install"];
  if (installArgs) {
    args.push(...installArgs.split(/\s+/));
  }
  await runMise(args);

  // 3. Add shims to PATH
  addToPath();
}

/** Install mise via the official installer script. */
async function installMise(): Promise<void> {
  if (existsSync(join(MISE_INSTALL_DIR, "mise"))) {
    core.info("mise binary already present, skipping install");
    return;
  }
  core.info("Installing mise...");
  await exec.exec("bash", ["-c", "curl -fsSL https://mise.jdx.dev/install.sh | bash"], {
    env: { ...process.env, MISE_INSTALL_PATH: join(MISE_INSTALL_DIR, "mise"), RUSTUP_HOME },
  });
}

/** Run a mise command using the full binary path. */
async function runMise(args: string[]): Promise<void> {
  const miseBin = join(MISE_INSTALL_DIR, "mise");
  await exec.exec(miseBin, args, {
    env: {
      ...process.env,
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
  core.exportVariable("RUSTUP_HOME", RUSTUP_HOME);
}

run().catch((err) => core.setFailed(err instanceof Error ? err.message : String(err)));
