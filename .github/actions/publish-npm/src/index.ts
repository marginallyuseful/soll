import * as core from "@actions/core";
import * as exec from "@actions/exec";
import { writeFileSync, mkdirSync, copyFileSync, chmodSync } from "fs";
import { join } from "path";
import { supportsTrustedPublishing } from "./npm-version";
import {
  generatePlatformPackageJson,
  generateRootPackageJson,
  PLATFORM_TARGETS,
  type ProductKind,
} from "./packages";

type Mode = "publish" | "promote";

async function npmPublish(
  packageDir: string,
  registry: string,
  tag: string,
  provenance: boolean,
): Promise<void> {
  const args = ["publish", "--registry", registry, "--tag", tag, "--access", "public"];
  if (provenance) {
    args.push("--provenance");
  }
  await exec.exec("npm", args, {
    cwd: packageDir,
  });
}

const NPMJS_REGISTRY = "https://registry.npmjs.org";
const NPM_FOR_TRUSTED_PUBLISHING = "npm@^11.5.1";

async function npmVersion(): Promise<string> {
  const { stdout } = await exec.getExecOutput("npm", ["--version"]);
  return stdout.trim();
}

async function ensureNpmSupportsTrustedPublishing(): Promise<void> {
  const before = await npmVersion();
  if (supportsTrustedPublishing(before)) {
    core.info(`npm ${before} supports trusted publishing`);
    return;
  }
  core.info(
    `npm ${before} is too old for trusted publishing. Installing ${NPM_FOR_TRUSTED_PUBLISHING}.`,
  );
  await exec.exec("npm", ["install", "--global", NPM_FOR_TRUSTED_PUBLISHING]);
  const after = await npmVersion();
  if (!supportsTrustedPublishing(after)) {
    throw new Error(
      `Trusted publishing needs npm 11.5.1 or newer. npm is ${after} after the upgrade.`,
    );
  }
  core.info(`npm upgraded from ${before} to ${after}`);
}

async function npmDistTagAdd(packageSpec: string, tag: string, registry: string): Promise<void> {
  await exec.exec("npm", ["dist-tag", "add", packageSpec, tag, "--registry", registry]);
}

/** Generate the bin.mjs shim that resolves and execs the platform-specific CLI binary. */
function generateBinShim(scope: string, baseName: string): string {
  return `#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);

const PLATFORMS = {
  "darwin-arm64": "${scope}/${baseName}-darwin-arm64/soll",
  "linux-x64": "${scope}/${baseName}-linux-x64-gnu/soll",
  "linux-arm64": "${scope}/${baseName}-linux-arm64-gnu/soll",
};

const key = \`\${process.platform}-\${process.arch}\`;
const pkg = PLATFORMS[key];
if (!pkg) {
  console.error(\`Unsupported platform: \${key}. Supported: \${Object.keys(PLATFORMS).join(", ")}\`);
  process.exit(1);
}

const bin = require.resolve(pkg);
try {
  execFileSync(bin, process.argv.slice(2), { stdio: "inherit" });
} catch (e) {
  process.exit(e.status ?? 1);
}
`;
}

async function run(): Promise<void> {
  try {
    const mode = core.getInput("mode", { required: true }) as Mode;
    const version = core.getInput("version", { required: true });
    const registry = core.getInput("registry") || NPMJS_REGISTRY;
    const tag = core.getInput("tag") || "latest";
    const provenance = core.getInput("provenance") === "true";
    const product = (core.getInput("product") || "native") as ProductKind;
    const scope = "@marginallyuseful";
    const baseName = product === "cli" ? "soll-cli" : "soll-native";

    if (mode === "promote") {
      const fromVersion = core.getInput("from-version", { required: true });

      for (const target of PLATFORM_TARGETS) {
        const pkgName = `${scope}/${baseName}-${target.name}`;
        await npmDistTagAdd(`${pkgName}@${fromVersion}`, tag, registry);
        core.info(`Promoted ${pkgName}@${fromVersion} → ${tag}`);
      }

      const rootPkg = `${scope}/${baseName}`;
      await npmDistTagAdd(`${rootPkg}@${fromVersion}`, tag, registry);
      core.info(`Promoted ${rootPkg}@${fromVersion} → ${tag}`);
      return;
    }

    const artifactsDir = core.getInput("artifacts-dir", { required: true });
    const indexJsPath =
      product === "native" ? core.getInput("index-js-path", { required: true }) : "";
    const indexDtsPath =
      product === "native" ? core.getInput("index-dts-path", { required: true }) : "";

    if (registry === NPMJS_REGISTRY) {
      await ensureNpmSupportsTrustedPublishing();
    }

    for (const target of PLATFORM_TARGETS) {
      const pkgDir = join("npm-staging", `${baseName}-${target.name}`);
      mkdirSync(pkgDir, { recursive: true });

      const pkgJson = generatePlatformPackageJson(scope, baseName, version, target, product);
      writeFileSync(join(pkgDir, "package.json"), JSON.stringify(pkgJson, null, 2));

      if (product === "cli") {
        const binDest = join(pkgDir, "soll");
        copyFileSync(join(artifactsDir, `soll-${target.name}`, "soll"), binDest);
        chmodSync(binDest, 0o755);
      } else {
        const nodeFile = `${baseName}.${target.name}.node`;
        copyFileSync(join(artifactsDir, `napi-${target.name}`, nodeFile), join(pkgDir, nodeFile));
      }

      await npmPublish(pkgDir, registry, tag, provenance);
      core.info(`Published ${pkgJson.name}@${version}`);
    }

    const rootDir = join("npm-staging", baseName);
    mkdirSync(rootDir, { recursive: true });

    const rootPkg = generateRootPackageJson(scope, baseName, version, PLATFORM_TARGETS, product);
    writeFileSync(join(rootDir, "package.json"), JSON.stringify(rootPkg, null, 2));

    if (product === "cli") {
      writeFileSync(join(rootDir, "bin.mjs"), generateBinShim(scope, baseName));
    } else {
      copyFileSync(indexJsPath, join(rootDir, "index.js"));
      copyFileSync(indexDtsPath, join(rootDir, "index.d.ts"));
    }

    await npmPublish(rootDir, registry, tag, provenance);
    core.info(`Published ${rootPkg.name}@${version}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();
