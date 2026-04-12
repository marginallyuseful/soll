import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as cache from "@actions/cache";
import { existsSync } from "fs";
import { join } from "path";
import { createHash } from "crypto";
import { readFileSync } from "fs";

const HOME = process.env["HOME"] ?? "/root";

/** Directory where the mise binary itself is installed by the installer script. */
const MISE_INSTALL_DIR = join(HOME, ".local/bin");

/** Mise data directory — where tool installations and shims live. */
const MISE_DATA_DIR =
  process.env["MISE_DATA_DIR"] ??
  join(HOME, ".local/share/mise");

/** Mise shims directory — added to PATH so installed tools are callable. */
const MISE_SHIMS_DIR = join(MISE_DATA_DIR, "shims");

/** Whether we're in the post step (cache save). */
const isPost = !!core.getState("isPost");

async function run(): Promise<void> {
  if (isPost) {
    await post();
    return;
  }

  // Mark that main has run so the post step can detect itself.
  core.saveState("isPost", "true");

  const installArgs = core.getInput("install_args");
  const cacheEnabled = core.getInput("cache") === "true";

  // 1. Restore cache (before installing mise, since mise itself is cached)
  if (cacheEnabled) {
    const key = buildCacheKey(installArgs);
    core.saveState("cacheKey", key);
    const restored = await cache.restoreCache([MISE_INSTALL_DIR, MISE_DATA_DIR], key);
    if (restored) {
      core.info(`Cache restored: ${restored}`);
      core.saveState("cacheHit", "true");
    } else {
      core.info("Cache miss — installing tools from scratch");
    }
  }

  // 2. Install mise binary (may already exist from cache)
  await installMise();

  // 3. Always run mise install — even on cache hit, to ensure tools are present
  const args = ["install"];
  if (installArgs) {
    args.push(...installArgs.split(/\s+/));
  }
  await runMise(args);

  // 4. Add shims to PATH
  addToPath();
}

/** Post step: save cache if it wasn't a hit. */
async function post(): Promise<void> {
  const cacheKey = core.getState("cacheKey");
  const cacheHit = core.getState("cacheHit");
  if (!cacheKey || cacheHit) return;

  try {
    await cache.saveCache([MISE_INSTALL_DIR, MISE_DATA_DIR], cacheKey);
    core.info(`Cache saved: ${cacheKey}`);
  } catch (err) {
    core.warning(`Cache save failed: ${err}`);
  }
}

/** Install mise via the official installer script. */
async function installMise(): Promise<void> {
  if (existsSync(join(MISE_INSTALL_DIR, "mise"))) {
    core.info("mise binary already present, skipping install");
    return;
  }
  core.info("Installing mise...");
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

/** Build a deterministic cache key from install_args and config files. */
function buildCacheKey(installArgs: string): string {
  const parts = ["mise", process.platform, process.arch];

  // Include mise.toml hash if present for reproducibility.
  const workspace = process.env["GITHUB_WORKSPACE"] ?? ".";
  const configFile = join(workspace, ".mise.toml");
  if (existsSync(configFile)) {
    const hash = createHash("sha256")
      .update(readFileSync(configFile))
      .digest("hex")
      .slice(0, 16);
    parts.push(hash);
  }

  if (installArgs) {
    const hash = createHash("sha256")
      .update(installArgs)
      .digest("hex")
      .slice(0, 8);
    parts.push(hash);
  }

  return parts.join("-");
}

run().catch((err) => core.setFailed(err instanceof Error ? err.message : String(err)));
