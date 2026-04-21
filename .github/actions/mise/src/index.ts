import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as cache from "@actions/cache";
import { existsSync } from "fs";
import { join } from "path";

const HOME = process.env["HOME"] ?? "/root";

/** Mise data directory — where tool installations and shims live. */
const MISE_DATA_DIR = process.env["MISE_DATA_DIR"] ?? join(HOME, ".local/share/mise");

/** Directory where the mise binary itself lives — inside the data dir so
 * a single cache entry covers both mise and its tool installations. */
const MISE_INSTALL_DIR = join(MISE_DATA_DIR, "bin");

/** Mise shims directory — added to PATH so installed tools are callable. */
const MISE_SHIMS_DIR = join(MISE_DATA_DIR, "shims");

/** Place RUSTUP_HOME inside the mise data dir so rustup toolchains are
 * covered by the same cache entry as mise itself. */
const RUSTUP_HOME = join(MISE_DATA_DIR, "rustup");

/** Cache key prefix — the full key includes install_args so different tool
 * sets don't collide. */
const CACHE_KEY_PREFIX = "mise-v1-";

async function run(): Promise<void> {
  const installArgs = core.getInput("install_args");
  const cacheKey = `${CACHE_KEY_PREFIX}${installArgs.replace(/\s+/g, "-")}`;

  // 1. Restore cache
  const hit = await cache.restoreCache([MISE_DATA_DIR], cacheKey);
  if (hit) {
    core.info(`Cache hit: ${hit}`);
  } else {
    core.info("Cache miss");
  }

  // 2. Install mise binary if not cached
  await installMise();

  // 3. Run mise install (no-op when tools are already present)
  const args = ["install"];
  if (installArgs) {
    args.push(...installArgs.split(/\s+/));
  }
  await runMise(args);

  // 4. Add shims to PATH
  addToPath();

  // 5. Save cache on miss
  if (!hit) {
    try {
      await cache.saveCache([MISE_DATA_DIR], cacheKey);
      core.info("Cache saved");
    } catch (e) {
      core.warning(`Failed to save cache: ${e}`);
    }
  }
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
