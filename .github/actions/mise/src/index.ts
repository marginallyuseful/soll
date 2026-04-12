import * as core from "@actions/core";
import * as exec from "@actions/exec";
import { existsSync } from "fs";
import { join } from "path";

const HOME = process.env["HOME"] ?? "/root";

/** Directory where the mise binary itself is installed by the installer script. */
const MISE_INSTALL_DIR = join(HOME, ".local/bin");

/** Mise data directory — where tool installations and shims live. */
const MISE_DATA_DIR =
  process.env["MISE_DATA_DIR"] ??
  join(HOME, ".local/share/mise");

/** Mise shims directory — added to PATH so installed tools are callable. */
const MISE_SHIMS_DIR = join(MISE_DATA_DIR, "shims");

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
  const { mkdirSync } = await import("fs");
  mkdirSync(MISE_INSTALL_DIR, { recursive: true });
  await exec.exec("bash", ["-c", "curl -fsSL https://mise.jdx.dev/install.sh | bash"]);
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
    },
  });
}

/** Add mise bin and shims directories to PATH. */
function addToPath(): void {
  core.addPath(MISE_INSTALL_DIR);
  core.addPath(MISE_SHIMS_DIR);
}

run().catch((err) => core.setFailed(err instanceof Error ? err.message : String(err)));
