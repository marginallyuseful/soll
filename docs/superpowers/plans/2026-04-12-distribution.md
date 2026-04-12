# Distribution Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Publish the Soll CLI via Homebrew and the `@soll/native` NAPI package to npm, with cross-platform prebuilt binaries for macOS (arm64/x64) and Linux (glibc + musl, x64/arm64).

**Architecture:** Five custom GitHub Actions (TypeScript, bundled via esbuild, dist checked into LFS) orchestrated by a single `ci.yml` workflow. PR pushes build affected artifacts and publish previews to GitHub Packages. Main pushes build + publish dev versions to public registries. Release is gated by a deployment environment approval — promoting existing artifacts with zero recompilation.

**Tech Stack:** TypeScript (actions), esbuild (bundling), GitHub Actions, napi-rs, cargo-zigbuild (cross-compilation), Homebrew (CLI distribution), npm (NAPI distribution)

**Design brief:** `docs/briefs/brief-distribution.md`

---

## File Structure

**New files:**
- `.github/actions/package.json` — shared deps for all actions
- `.github/actions/tsconfig.json` — shared TS config
- `.github/actions/build.mjs` — esbuild script, builds all actions
- `.github/actions/jest.config.ts` — jest config for action tests
- `.github/actions/soll/action.yml` — scope-check action definition
- `.github/actions/soll/src/index.ts` — scope-check entry point
- `.github/actions/soll/src/scope.ts` — pure scope determination logic
- `.github/actions/soll/src/__tests__/scope.test.ts` — scope logic tests
- `.github/actions/build-cli/action.yml` — CLI build action definition
- `.github/actions/build-cli/src/index.ts` — CLI build entry point
- `.github/actions/build-napi/action.yml` — NAPI build action definition
- `.github/actions/build-napi/src/index.ts` — NAPI build entry point
- `.github/actions/publish-npm/action.yml` — npm publish action definition
- `.github/actions/publish-npm/src/index.ts` — npm publish entry point
- `.github/actions/publish-npm/src/packages.ts` — package.json generation logic
- `.github/actions/publish-npm/src/__tests__/packages.test.ts` — package generation tests
- `.github/actions/publish-homebrew/action.yml` — Homebrew publish action definition
- `.github/actions/publish-homebrew/src/index.ts` — Homebrew publish entry point
- `.github/actions/publish-homebrew/src/formula.ts` — formula generation logic
- `.github/actions/publish-homebrew/src/__tests__/formula.test.ts` — formula generation tests
- `.github/actions/soll/dist/index.js` — bundled scope-check action (LFS)
- `.github/actions/build-cli/dist/index.js` — bundled CLI build action (LFS)
- `.github/actions/build-napi/dist/index.js` — bundled NAPI build action (LFS)
- `.github/actions/publish-npm/dist/index.js` — bundled npm publish action (LFS)
- `.github/actions/publish-homebrew/dist/index.js` — bundled Homebrew publish action (LFS)
- `.github/workflows/ci.yml` — single CI workflow

**Modified files:**
- `.gitattributes` — add LFS tracking for action dist bundles
- `pnpm-workspace.yaml` — add `.github/actions` to workspace

---

### Task 1: Action build infrastructure

**Files:**
- Create: `.github/actions/package.json`
- Create: `.github/actions/tsconfig.json`
- Create: `.github/actions/build.mjs`
- Create: `.github/actions/jest.config.ts`
- Modify: `.gitattributes`
- Modify: `pnpm-workspace.yaml`

- [ ] **Step 1: Add LFS tracking for action dist bundles**

Append to `.gitattributes`:

```
.github/actions/*/dist/*.js filter=lfs diff=lfs merge=lfs -text
```

- [ ] **Step 2: Add `.github/actions` to pnpm workspace**

Current `pnpm-workspace.yaml`:
```yaml
packages:
  - "packages/*"
  - "crates/napi"
```

Add `.github/actions`:
```yaml
packages:
  - "packages/*"
  - "crates/napi"
  - ".github/actions"
```

- [ ] **Step 3: Create `.github/actions/package.json`**

```json
{
  "private": true,
  "name": "@soll/actions",
  "scripts": {
    "build": "node build.mjs",
    "test": "jest"
  },
  "dependencies": {
    "@actions/cache": "^4.0.0",
    "@actions/core": "^1.11.0",
    "@actions/exec": "^1.1.0",
    "@actions/github": "^6.0.0",
    "@actions/glob": "^0.5.0",
    "@actions/io": "^1.1.0"
  },
  "devDependencies": {
    "@types/jest": "^29.0.0",
    "@types/node": "^20.0.0",
    "esbuild": "^0.25.0",
    "jest": "^29.0.0",
    "ts-jest": "^29.0.0",
    "typescript": "^5.0.0"
  }
}
```

- [ ] **Step 4: Create `.github/actions/tsconfig.json`**

```json
{
  "compilerOptions": {
    "target": "ES2022",
    "module": "CommonJS",
    "moduleResolution": "node",
    "strict": true,
    "esModuleInterop": true,
    "skipLibCheck": true,
    "forceConsistentCasingInFileNames": true,
    "resolveJsonModule": true,
    "declaration": false,
    "sourceMap": true,
    "outDir": "dist",
    "rootDir": "."
  },
  "include": ["*/src/**/*.ts"],
  "exclude": ["node_modules", "*/dist"]
}
```

- [ ] **Step 5: Create `.github/actions/jest.config.ts`**

```typescript
import type { Config } from "jest";

const config: Config = {
  preset: "ts-jest",
  testEnvironment: "node",
  roots: ["<rootDir>"],
  testMatch: ["**/__tests__/**/*.test.ts"],
};

export default config;
```

- [ ] **Step 6: Create `.github/actions/build.mjs`**

```javascript
import { build } from "esbuild";
import { readdirSync, statSync } from "fs";
import { join } from "path";

const actionsDir = new URL(".", import.meta.url).pathname;
const actionNames = readdirSync(actionsDir).filter((name) => {
  const dir = join(actionsDir, name, "src");
  try {
    return statSync(dir).isDirectory();
  } catch {
    return false;
  }
});

for (const name of actionNames) {
  await build({
    entryPoints: [join(actionsDir, name, "src", "index.ts")],
    bundle: true,
    platform: "node",
    target: "node20",
    outfile: join(actionsDir, name, "dist", "index.js"),
    sourcemap: true,
    minify: false,
  });
  console.log(`Built ${name}/dist/index.js`);
}
```

- [ ] **Step 7: Install dependencies and verify build scaffold**

Run:
```bash
cd .github/actions && pnpm install
```
Expected: lockfile updated, dependencies installed.

- [ ] **Step 8: Commit**

```bash
git add .gitattributes pnpm-workspace.yaml .github/actions/package.json .github/actions/tsconfig.json .github/actions/jest.config.ts .github/actions/build.mjs pnpm-lock.yaml
git commit -m "build: add GitHub Actions TypeScript infrastructure"
```

---

### Task 2: Scope-check action (soll)

**Files:**
- Create: `.github/actions/soll/src/scope.ts`
- Create: `.github/actions/soll/src/__tests__/scope.test.ts`
- Create: `.github/actions/soll/src/index.ts`
- Create: `.github/actions/soll/action.yml`
- Build: `.github/actions/soll/dist/index.js`

- [ ] **Step 1: Write failing tests for scope determination**

Create `.github/actions/soll/src/__tests__/scope.test.ts`:

```typescript
import { determineScope, type ScopeOutputs } from "../scope";

describe("determineScope", () => {
  it("marks CLI rebuild when cli crate is affected", () => {
    const result = determineScope(
      ["crates/cli/src/main.rs"],
      ["crates/cli/src/main.rs"],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks NAPI rebuild when napi crate is affected", () => {
    const result = determineScope(
      ["crates/napi/src/lib.rs"],
      ["crates/napi/src/lib.rs"],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("marks both when shared crate is affected", () => {
    const result = determineScope(
      ["crates/core/src/lib.rs", "crates/cli/src/main.rs", "crates/napi/src/lib.rs"],
      ["crates/core/src/lib.rs"],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(true);
  });

  it("rebuilds everything when ci.yml changes", () => {
    const result = determineScope([], [".github/workflows/ci.yml"]);
    expect(result).toEqual({
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    });
  });

  it("rebuilds everything when Cargo.lock changes", () => {
    const result = determineScope([], ["Cargo.lock"]);
    expect(result).toEqual({
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    });
  });

  it("marks CLI rebuild when build-cli action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/build-cli/src/index.ts"],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks CLI rebuild when soll action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/soll/src/index.ts"],
    );
    expect(result.buildCli).toBe(true);
  });

  it("marks NAPI rebuild when build-napi action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/build-napi/src/index.ts"],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("marks Homebrew update when publish-homebrew action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/publish-homebrew/src/index.ts"],
    );
    expect(result.updateHomebrew).toBe(true);
  });

  it("marks npm publish when publish-npm action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/publish-npm/src/index.ts"],
    );
    expect(result.publishNpm).toBe(true);
  });

  it("triggers Homebrew update when CLI needs rebuild", () => {
    const result = determineScope(
      ["crates/cli/src/main.rs"],
      ["crates/cli/src/main.rs"],
    );
    expect(result.buildCli).toBe(true);
    expect(result.updateHomebrew).toBe(true);
  });

  it("triggers npm publish when NAPI needs rebuild", () => {
    const result = determineScope(
      ["crates/napi/src/lib.rs"],
      ["crates/napi/src/lib.rs"],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.publishNpm).toBe(true);
  });

  it("returns all false when only docs change", () => {
    const result = determineScope([], ["docs/README.md"]);
    expect(result).toEqual({
      buildCli: false,
      buildNapi: false,
      updateHomebrew: false,
      publishNpm: false,
    });
  });
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run:
```bash
cd .github/actions && pnpm test -- --testPathPattern=scope
```
Expected: FAIL — `Cannot find module '../scope'`

- [ ] **Step 3: Implement scope determination logic**

Create `.github/actions/soll/src/scope.ts`:

```typescript
/** Outputs from scope analysis — which artifact groups need work. */
export interface ScopeOutputs {
  buildCli: boolean;
  buildNapi: boolean;
  updateHomebrew: boolean;
  publishNpm: boolean;
}

/**
 * Determine which artifact groups need rebuilding based on affected and changed files.
 *
 * Uses two layers:
 * 1. Soll `affected` output (transitive Rust source deps) — `affectedFiles`
 * 2. Path-prefix rules for CI infrastructure — applied to the union of `affectedFiles` + `changedFiles`
 */
export function determineScope(
  affectedFiles: readonly string[],
  changedFiles: readonly string[],
): ScopeOutputs {
  const allFiles = [...new Set([...affectedFiles, ...changedFiles])];

  const forceAll = changedFiles.some(
    (f) => f === ".github/workflows/ci.yml" || f === "Cargo.lock",
  );

  if (forceAll) {
    return {
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    };
  }

  const cliAffected = affectedFiles.some((f) => f.startsWith("crates/cli/"));
  const napiAffected = affectedFiles.some((f) => f.startsWith("crates/napi/"));

  const cliInfraChanged = allFiles.some(
    (f) =>
      f.startsWith(".github/actions/build-cli/") ||
      f.startsWith(".github/actions/soll/"),
  );
  const napiInfraChanged = allFiles.some((f) =>
    f.startsWith(".github/actions/build-napi/"),
  );
  const homebrewInfraChanged = allFiles.some((f) =>
    f.startsWith(".github/actions/publish-homebrew/"),
  );
  const npmInfraChanged = allFiles.some((f) =>
    f.startsWith(".github/actions/publish-npm/"),
  );

  const buildCli = cliAffected || cliInfraChanged;
  const buildNapi = napiAffected || napiInfraChanged;

  return {
    buildCli,
    buildNapi,
    updateHomebrew: buildCli || homebrewInfraChanged,
    publishNpm: buildNapi || npmInfraChanged,
  };
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run:
```bash
cd .github/actions && pnpm test -- --testPathPattern=scope
```
Expected: all 12 tests PASS

- [ ] **Step 5: Write the action entry point**

Create `.github/actions/soll/src/index.ts`:

```typescript
import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as cache from "@actions/cache";
import { determineScope } from "./scope";

const CACHE_KEY_PREFIX = "soll-binary-";
const BINARY_PATH = "/usr/local/bin/soll";

/** Restore cached soll binary, falling back to cargo install. */
async function bootstrapSoll(): Promise<string> {
  const cacheKey = `${CACHE_KEY_PREFIX}${process.env.GITHUB_SHA}`;
  const restoreKeys = [CACHE_KEY_PREFIX];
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
    "filescope",
    "--root",
    "/usr/local",
    "--debug",
  ]);
  // Rename filescope → soll for consistent naming
  await exec.exec("mv", ["/usr/local/bin/filescope", BINARY_PATH]);
  return BINARY_PATH;
}

/** Get list of changed files from git diff. */
async function getChangedFiles(baseRef: string): Promise<string[]> {
  let output = "";
  await exec.exec("git", ["diff", "--name-only", `${baseRef}...HEAD`], {
    listeners: { stdout: (data) => (output += data.toString()) },
  });
  return output.trim().split("\n").filter(Boolean);
}

/** Run soll affected and return the affected file list. */
async function getAffectedFiles(
  sollPath: string,
  changedFiles: string[],
): Promise<string[]> {
  if (changedFiles.length === 0) return [];

  let output = "";
  try {
    await exec.exec(sollPath, ["affected", "--changed", ...changedFiles], {
      listeners: { stdout: (data) => (output += data.toString()) },
    });
  } catch {
    core.warning("soll affected failed — treating all files as affected");
    return changedFiles;
  }

  try {
    const result = JSON.parse(output);
    return result.data?.files ?? [];
  } catch {
    core.warning("Failed to parse soll output — treating changed as affected");
    return changedFiles;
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
    const changedFiles = await getChangedFiles(baseRef);
    core.info(`Changed files: ${changedFiles.length}`);

    const affectedFiles = await getAffectedFiles(sollPath, changedFiles);
    core.info(`Affected files: ${affectedFiles.length}`);

    const scope = determineScope(affectedFiles, changedFiles);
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
```

- [ ] **Step 6: Create the action definition**

Create `.github/actions/soll/action.yml`:

```yaml
name: "Soll Scope Check"
description: "Run soll affected to determine which artifacts need building"

inputs:
  base-ref:
    description: "Git ref to diff against (e.g., origin/main, previous tag)"
    required: true
  force-all:
    description: "Skip scope analysis and build everything"
    required: false
    default: "false"

outputs:
  build-cli:
    description: "Whether CLI binaries need rebuilding"
    value: ${{ steps.scope.outputs.build-cli }}
  build-napi:
    description: "Whether NAPI .node files need rebuilding"
    value: ${{ steps.scope.outputs.build-napi }}
  update-homebrew:
    description: "Whether Homebrew formula needs updating"
    value: ${{ steps.scope.outputs.update-homebrew }}
  publish-npm:
    description: "Whether npm packages need publishing"
    value: ${{ steps.scope.outputs.publish-npm }}

runs:
  using: "node20"
  main: "dist/index.js"
```

- [ ] **Step 7: Build and verify**

Run:
```bash
cd .github/actions && pnpm build
ls soll/dist/index.js
```
Expected: `soll/dist/index.js` exists

- [ ] **Step 8: Commit**

```bash
git add .github/actions/soll/
git commit -m "feat: add soll scope-check action"
```

---

### Task 3: CLI build action

**Files:**
- Create: `.github/actions/build-cli/action.yml`
- Create: `.github/actions/build-cli/src/index.ts`
- Build: `.github/actions/build-cli/dist/index.js`

- [ ] **Step 1: Create the action definition**

Create `.github/actions/build-cli/action.yml`:

```yaml
name: "Build Soll CLI"
description: "Cross-compile the Soll CLI binary for a single target"

inputs:
  target:
    description: "Rust target triple (e.g., aarch64-apple-darwin)"
    required: true

outputs:
  artifact-name:
    description: "Name of the uploaded artifact"
    value: ${{ steps.build.outputs.artifact-name }}

runs:
  using: "node20"
  main: "dist/index.js"
```

- [ ] **Step 2: Write the entry point**

Create `.github/actions/build-cli/src/index.ts`:

```typescript
import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as io from "@actions/io";
import { readFileSync } from "fs";
import { join } from "path";

/** Map target triple to a human-readable artifact name. */
function artifactName(target: string): string {
  const map: Record<string, string> = {
    "aarch64-apple-darwin": "soll-darwin-arm64",
    "x86_64-apple-darwin": "soll-darwin-x64",
    "x86_64-unknown-linux-gnu": "soll-linux-x64-gnu",
    "aarch64-unknown-linux-gnu": "soll-linux-arm64-gnu",
    "x86_64-unknown-linux-musl": "soll-linux-x64-musl",
    "aarch64-unknown-linux-musl": "soll-linux-arm64-musl",
  };
  return map[target] ?? `soll-${target}`;
}

/** Whether this target needs cargo-zigbuild for cross-compilation. */
function needsZigbuild(target: string): boolean {
  return (
    target.includes("aarch64-unknown-linux") ||
    target.includes("musl")
  );
}

async function run(): Promise<void> {
  try {
    const target = core.getInput("target", { required: true });
    const name = artifactName(target);

    core.info(`Building CLI for ${target} (artifact: ${name})`);

    // Add the target if not already installed
    await exec.exec("rustup", ["target", "add", target]);

    const cargoCmd = needsZigbuild(target) ? "cargo-zigbuild" : "cargo";
    const buildArgs =
      cargoCmd === "cargo-zigbuild"
        ? [
            "zigbuild",
            "--release",
            "-p",
            "filescope-cli",
            "--target",
            target,
          ]
        : [
            "build",
            "--release",
            "-p",
            "filescope-cli",
            "--target",
            target,
          ];

    await exec.exec(cargoCmd === "cargo-zigbuild" ? "cargo" : "cargo", buildArgs);

    // Locate the binary
    const ext = target.includes("windows") ? ".exe" : "";
    const srcBin = join("target", target, "release", `filescope${ext}`);

    // Rename to soll and stage for upload
    const stagingDir = join("staging", name);
    await io.mkdirP(stagingDir);
    const destBin = join(stagingDir, `soll${ext}`);
    await io.cp(srcBin, destBin);

    // Make executable
    if (!target.includes("windows")) {
      await exec.exec("chmod", ["+x", destBin]);
    }

    // Generate SHA256 checksum
    let sha256 = "";
    await exec.exec("shasum", ["-a", "256", destBin], {
      listeners: {
        stdout: (data) => (sha256 += data.toString()),
      },
    });
    const checksum = sha256.trim().split(/\s+/)[0];
    core.info(`SHA256: ${checksum}`);

    // Write checksum file
    const { writeFileSync } = await import("fs");
    writeFileSync(join(stagingDir, "sha256.txt"), `${checksum}  soll${ext}\n`);

    // Upload as artifact using the @actions/artifact package
    const artifact = await import("@actions/artifact");
    const client = artifact.default ?? artifact;
    // Use uploadArtifact from the DefaultArtifactClient
    const artifactClient = new client.DefaultArtifactClient();
    await artifactClient.uploadArtifact(name, [destBin, join(stagingDir, "sha256.txt")], stagingDir);

    core.setOutput("artifact-name", name);
    core.info(`Uploaded artifact: ${name}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();
```

- [ ] **Step 3: Build and verify**

Run:
```bash
cd .github/actions && pnpm build
ls build-cli/dist/index.js
```
Expected: `build-cli/dist/index.js` exists

- [ ] **Step 4: Commit**

```bash
git add .github/actions/build-cli/
git commit -m "feat: add build-cli action for cross-platform CLI compilation"
```

---

### Task 4: NAPI build action

**Files:**
- Create: `.github/actions/build-napi/action.yml`
- Create: `.github/actions/build-napi/src/index.ts`
- Build: `.github/actions/build-napi/dist/index.js`

- [ ] **Step 1: Create the action definition**

Create `.github/actions/build-napi/action.yml`:

```yaml
name: "Build Soll NAPI"
description: "Cross-compile the Soll NAPI .node binary for a single target"

inputs:
  target:
    description: "Rust target triple (e.g., aarch64-apple-darwin)"
    required: true

outputs:
  artifact-name:
    description: "Name of the uploaded artifact"
    value: ${{ steps.build.outputs.artifact-name }}
  node-file:
    description: "Name of the .node file"
    value: ${{ steps.build.outputs.node-file }}

runs:
  using: "node20"
  main: "dist/index.js"
```

- [ ] **Step 2: Write the entry point**

Create `.github/actions/build-napi/src/index.ts`:

```typescript
import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as io from "@actions/io";
import { join } from "path";

interface TargetInfo {
  /** Platform name for the .node file (e.g., "darwin-arm64"). */
  platformName: string;
  /** File extension of the compiled library on this platform. */
  libExt: string;
  /** Whether this target needs cargo-zigbuild. */
  zigbuild: boolean;
}

const TARGET_MAP: Record<string, TargetInfo> = {
  "aarch64-apple-darwin": {
    platformName: "darwin-arm64",
    libExt: ".dylib",
    zigbuild: false,
  },
  "x86_64-apple-darwin": {
    platformName: "darwin-x64",
    libExt: ".dylib",
    zigbuild: false,
  },
  "x86_64-unknown-linux-gnu": {
    platformName: "linux-x64-gnu",
    libExt: ".so",
    zigbuild: false,
  },
  "aarch64-unknown-linux-gnu": {
    platformName: "linux-arm64-gnu",
    libExt: ".so",
    zigbuild: true,
  },
  "x86_64-unknown-linux-musl": {
    platformName: "linux-x64-musl",
    libExt: ".so",
    zigbuild: true,
  },
  "aarch64-unknown-linux-musl": {
    platformName: "linux-arm64-musl",
    libExt: ".so",
    zigbuild: true,
  },
};

async function run(): Promise<void> {
  try {
    const target = core.getInput("target", { required: true });
    const info = TARGET_MAP[target];
    if (!info) {
      throw new Error(`Unsupported target: ${target}`);
    }

    const nodeFileName = `native.${info.platformName}.node`;
    const artifactNameStr = `napi-${info.platformName}`;

    core.info(
      `Building NAPI for ${target} → ${nodeFileName} (artifact: ${artifactNameStr})`,
    );

    await exec.exec("rustup", ["target", "add", target]);

    const buildArgs = info.zigbuild
      ? ["zigbuild", "--release", "-p", "filescope-napi", "--target", target]
      : ["build", "--release", "-p", "filescope-napi", "--target", target];

    await exec.exec("cargo", buildArgs);

    // Locate the compiled library
    const libPrefix = process.platform === "darwin" ? "lib" : "lib";
    const libName = `${libPrefix}filescope_napi${info.libExt}`;
    const srcLib = join("target", target, "release", libName);

    // Copy and rename to .node file
    const stagingDir = join("staging", artifactNameStr);
    await io.mkdirP(stagingDir);
    const destNode = join(stagingDir, nodeFileName);
    await io.cp(srcLib, destNode);

    const artifact = await import("@actions/artifact");
    const client = new artifact.DefaultArtifactClient();
    await client.uploadArtifact(artifactNameStr, [destNode], stagingDir);

    core.setOutput("artifact-name", artifactNameStr);
    core.setOutput("node-file", nodeFileName);
    core.info(`Uploaded artifact: ${artifactNameStr}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();
```

- [ ] **Step 3: Build and verify**

Run:
```bash
cd .github/actions && pnpm build
ls build-napi/dist/index.js
```
Expected: `build-napi/dist/index.js` exists

- [ ] **Step 4: Commit**

```bash
git add .github/actions/build-napi/
git commit -m "feat: add build-napi action for cross-platform .node compilation"
```

---

### Task 5: npm publish action

**Files:**
- Create: `.github/actions/publish-npm/src/packages.ts`
- Create: `.github/actions/publish-npm/src/__tests__/packages.test.ts`
- Create: `.github/actions/publish-npm/src/index.ts`
- Create: `.github/actions/publish-npm/action.yml`
- Build: `.github/actions/publish-npm/dist/index.js`

- [ ] **Step 1: Write failing tests for package generation**

Create `.github/actions/publish-npm/src/__tests__/packages.test.ts`:

```typescript
import {
  generatePlatformPackageJson,
  generateRootPackageJson,
  PLATFORM_TARGETS,
  type PlatformTarget,
} from "../packages";

describe("generatePlatformPackageJson", () => {
  const darwinArm64: PlatformTarget = {
    name: "darwin-arm64",
    os: "darwin",
    cpu: "arm64",
  };

  const linuxX64Gnu: PlatformTarget = {
    name: "linux-x64-gnu",
    os: "linux",
    cpu: "x64",
    libc: "glibc",
  };

  it("generates correct darwin package", () => {
    const pkg = generatePlatformPackageJson("@soll", "native", "1.1.0", darwinArm64);
    expect(pkg.name).toBe("@soll/native-darwin-arm64");
    expect(pkg.version).toBe("1.1.0");
    expect(pkg.os).toEqual(["darwin"]);
    expect(pkg.cpu).toEqual(["arm64"]);
    expect(pkg).not.toHaveProperty("libc");
    expect(pkg.main).toBe("native.darwin-arm64.node");
    expect(pkg.files).toEqual(["native.darwin-arm64.node"]);
  });

  it("generates correct linux glibc package with libc field", () => {
    const pkg = generatePlatformPackageJson("@soll", "native", "1.2.0", linuxX64Gnu);
    expect(pkg.name).toBe("@soll/native-linux-x64-gnu");
    expect(pkg.libc).toEqual(["glibc"]);
  });

  it("uses correct license", () => {
    const pkg = generatePlatformPackageJson("@soll", "native", "1.1.0", darwinArm64);
    expect(pkg.license).toBe("LicenseRef-Proprietary");
  });
});

describe("generateRootPackageJson", () => {
  it("lists all platform packages as optional dependencies", () => {
    const pkg = generateRootPackageJson("@soll", "native", "1.3.0", PLATFORM_TARGETS);
    expect(pkg.name).toBe("@soll/native");
    expect(pkg.version).toBe("1.3.0");
    expect(pkg.optionalDependencies).toEqual({
      "@soll/native-darwin-arm64": "1.3.0",
      "@soll/native-darwin-x64": "1.3.0",
      "@soll/native-linux-x64-gnu": "1.3.0",
      "@soll/native-linux-arm64-gnu": "1.3.0",
      "@soll/native-linux-x64-musl": "1.3.0",
      "@soll/native-linux-arm64-musl": "1.3.0",
    });
  });

  it("includes index.js and index.d.ts in files", () => {
    const pkg = generateRootPackageJson("@soll", "native", "1.1.0", PLATFORM_TARGETS);
    expect(pkg.main).toBe("index.js");
    expect(pkg.types).toBe("index.d.ts");
    expect(pkg.files).toContain("index.js");
    expect(pkg.files).toContain("index.d.ts");
  });
});

describe("PLATFORM_TARGETS", () => {
  it("has 6 targets", () => {
    expect(PLATFORM_TARGETS).toHaveLength(6);
  });

  it("covers all expected platforms", () => {
    const names = PLATFORM_TARGETS.map((t) => t.name);
    expect(names).toContain("darwin-arm64");
    expect(names).toContain("darwin-x64");
    expect(names).toContain("linux-x64-gnu");
    expect(names).toContain("linux-arm64-gnu");
    expect(names).toContain("linux-x64-musl");
    expect(names).toContain("linux-arm64-musl");
  });
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run:
```bash
cd .github/actions && pnpm test -- --testPathPattern=packages
```
Expected: FAIL — `Cannot find module '../packages'`

- [ ] **Step 3: Implement package generation logic**

Create `.github/actions/publish-npm/src/packages.ts`:

```typescript
/** Platform target metadata for npm package.json generation. */
export interface PlatformTarget {
  /** Platform name used in package name and .node filename (e.g., "darwin-arm64"). */
  name: string;
  /** npm `os` field value. */
  os: string;
  /** npm `cpu` field value. */
  cpu: string;
  /** npm `libc` field value — only set for Linux targets. */
  libc?: string;
}

/** All supported platform targets. */
export const PLATFORM_TARGETS: PlatformTarget[] = [
  { name: "darwin-arm64", os: "darwin", cpu: "arm64" },
  { name: "darwin-x64", os: "darwin", cpu: "x64" },
  { name: "linux-x64-gnu", os: "linux", cpu: "x64", libc: "glibc" },
  { name: "linux-arm64-gnu", os: "linux", cpu: "arm64", libc: "glibc" },
  { name: "linux-x64-musl", os: "linux", cpu: "x64", libc: "musl" },
  { name: "linux-arm64-musl", os: "linux", cpu: "arm64", libc: "musl" },
];

/**
 * Generate a package.json for a single platform-specific npm package.
 *
 * Each platform package contains exactly one prebuilt `.node` binary.
 * npm uses the `os`, `cpu`, and `libc` fields to install only the matching package.
 */
export function generatePlatformPackageJson(
  scope: string,
  baseName: string,
  version: string,
  target: PlatformTarget,
): Record<string, unknown> {
  const nodeFile = `${baseName}.${target.name}.node`;
  const pkg: Record<string, unknown> = {
    name: `${scope}/${baseName}-${target.name}`,
    version,
    os: [target.os],
    cpu: [target.cpu],
    main: nodeFile,
    files: [nodeFile],
    license: "LicenseRef-Proprietary",
  };
  if (target.libc) {
    pkg.libc = [target.libc];
  }
  return pkg;
}

/**
 * Generate the root package.json for the main `@soll/native` package.
 *
 * The root package declares all platform packages as `optionalDependencies`.
 * npm installs only the one matching the user's platform/arch/libc.
 */
export function generateRootPackageJson(
  scope: string,
  baseName: string,
  version: string,
  targets: readonly PlatformTarget[],
): Record<string, unknown> {
  const optionalDependencies: Record<string, string> = {};
  for (const target of targets) {
    optionalDependencies[`${scope}/${baseName}-${target.name}`] = version;
  }
  return {
    name: `${scope}/${baseName}`,
    version,
    main: "index.js",
    types: "index.d.ts",
    files: ["index.js", "index.d.ts"],
    optionalDependencies,
    license: "LicenseRef-Proprietary",
  };
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run:
```bash
cd .github/actions && pnpm test -- --testPathPattern=packages
```
Expected: all tests PASS

- [ ] **Step 5: Write the action entry point**

Create `.github/actions/publish-npm/src/index.ts`:

```typescript
import * as core from "@actions/core";
import * as exec from "@actions/exec";
import { writeFileSync, mkdirSync, copyFileSync } from "fs";
import { join } from "path";
import {
  generatePlatformPackageJson,
  generateRootPackageJson,
  PLATFORM_TARGETS,
} from "./packages";

type Mode = "publish" | "promote";

async function npmPublish(
  packageDir: string,
  registry: string,
  tag: string,
): Promise<void> {
  await exec.exec("npm", ["publish", "--registry", registry, "--tag", tag], {
    cwd: packageDir,
  });
}

async function npmDistTagAdd(
  packageSpec: string,
  tag: string,
  registry: string,
): Promise<void> {
  await exec.exec("npm", [
    "dist-tag",
    "add",
    packageSpec,
    tag,
    "--registry",
    registry,
  ]);
}

async function run(): Promise<void> {
  try {
    const mode = core.getInput("mode", { required: true }) as Mode;
    const version = core.getInput("version", { required: true });
    const registry = core.getInput("registry") || "https://registry.npmjs.org";
    const tag = core.getInput("tag") || "latest";
    const scope = "@soll";
    const baseName = "native";

    if (mode === "promote") {
      // Zero-copy promotion: just add the "latest" tag to an existing version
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

    // Publish mode: generate package.json files, download artifacts, publish
    const artifactsDir = core.getInput("artifacts-dir", { required: true });
    const indexJsPath = core.getInput("index-js-path", { required: true });
    const indexDtsPath = core.getInput("index-dts-path", { required: true });

    // Publish each platform package
    for (const target of PLATFORM_TARGETS) {
      const pkgDir = join("npm-staging", `${baseName}-${target.name}`);
      mkdirSync(pkgDir, { recursive: true });

      const pkgJson = generatePlatformPackageJson(
        scope,
        baseName,
        version,
        target,
      );
      writeFileSync(join(pkgDir, "package.json"), JSON.stringify(pkgJson, null, 2));

      const nodeFile = `${baseName}.${target.name}.node`;
      copyFileSync(join(artifactsDir, `napi-${target.name}`, nodeFile), join(pkgDir, nodeFile));

      await npmPublish(pkgDir, registry, tag);
      core.info(`Published ${pkgJson.name}@${version}`);
    }

    // Publish the root package
    const rootDir = join("npm-staging", baseName);
    mkdirSync(rootDir, { recursive: true });

    const rootPkg = generateRootPackageJson(
      scope,
      baseName,
      version,
      PLATFORM_TARGETS,
    );
    writeFileSync(
      join(rootDir, "package.json"),
      JSON.stringify(rootPkg, null, 2),
    );
    copyFileSync(indexJsPath, join(rootDir, "index.js"));
    copyFileSync(indexDtsPath, join(rootDir, "index.d.ts"));

    await npmPublish(rootDir, registry, tag);
    core.info(`Published ${rootPkg.name}@${version}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();
```

- [ ] **Step 6: Create the action definition**

Create `.github/actions/publish-npm/action.yml`:

```yaml
name: "Publish Soll npm Packages"
description: "Publish or promote @soll/native platform packages on npm"

inputs:
  mode:
    description: "'publish' to upload new packages, 'promote' to retag existing ones"
    required: true
  version:
    description: "Version to publish or promote to (e.g., 0.0.0-dev.abc123 or 1.5.0)"
    required: true
  registry:
    description: "npm registry URL"
    required: false
    default: "https://registry.npmjs.org"
  tag:
    description: "npm dist-tag to apply"
    required: false
    default: "latest"
  from-version:
    description: "Version to promote from (required for mode=promote)"
    required: false
  artifacts-dir:
    description: "Directory containing downloaded NAPI artifacts (required for mode=publish)"
    required: false
  index-js-path:
    description: "Path to index.js for the root package (required for mode=publish)"
    required: false
  index-dts-path:
    description: "Path to index.d.ts for the root package (required for mode=publish)"
    required: false

runs:
  using: "node20"
  main: "dist/index.js"
```

- [ ] **Step 7: Build and verify**

Run:
```bash
cd .github/actions && pnpm build
ls publish-npm/dist/index.js
```
Expected: `publish-npm/dist/index.js` exists

- [ ] **Step 8: Commit**

```bash
git add .github/actions/publish-npm/
git commit -m "feat: add publish-npm action with platform package generation"
```

---

### Task 6: Homebrew publish action

**Files:**
- Create: `.github/actions/publish-homebrew/src/formula.ts`
- Create: `.github/actions/publish-homebrew/src/__tests__/formula.test.ts`
- Create: `.github/actions/publish-homebrew/src/index.ts`
- Create: `.github/actions/publish-homebrew/action.yml`
- Build: `.github/actions/publish-homebrew/dist/index.js`

- [ ] **Step 1: Write failing tests for formula generation**

Create `.github/actions/publish-homebrew/src/__tests__/formula.test.ts`:

```typescript
import { generateFormula, type FormulaAsset } from "../formula";

describe("generateFormula", () => {
  const assets: FormulaAsset[] = [
    {
      platform: "macos",
      arch: "arm64",
      url: "https://github.com/marginallyuseful/soll/releases/download/1/soll-darwin-arm64.tar.gz",
      sha256: "aaaa",
    },
    {
      platform: "macos",
      arch: "x64",
      url: "https://github.com/marginallyuseful/soll/releases/download/1/soll-darwin-x64.tar.gz",
      sha256: "bbbb",
    },
    {
      platform: "linux",
      arch: "x64",
      url: "https://github.com/marginallyuseful/soll/releases/download/1/soll-linux-x64-gnu.tar.gz",
      sha256: "cccc",
    },
    {
      platform: "linux",
      arch: "arm64",
      url: "https://github.com/marginallyuseful/soll/releases/download/1/soll-linux-arm64-gnu.tar.gz",
      sha256: "dddd",
    },
  ];

  it("generates valid Ruby formula", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain('class Soll < Formula');
    expect(formula).toContain('desc "Static import graph analyzer"');
    expect(formula).toContain('version "1"');
  });

  it("includes all platform URLs and checksums", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain("aaaa");
    expect(formula).toContain("bbbb");
    expect(formula).toContain("cccc");
    expect(formula).toContain("dddd");
  });

  it("uses platform-specific blocks", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain("on_macos");
    expect(formula).toContain("on_linux");
    expect(formula).toContain("Hardware::CPU.arm?");
    expect(formula).toContain("Hardware::CPU.intel?");
  });

  it("installs binary to bin", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain('bin.install "soll"');
  });

  it("has a test block", () => {
    const formula = generateFormula("soll", "1", assets);
    expect(formula).toContain("test do");
    expect(formula).toContain("system");
  });
});
```

- [ ] **Step 2: Run tests to verify they fail**

Run:
```bash
cd .github/actions && pnpm test -- --testPathPattern=formula
```
Expected: FAIL — `Cannot find module '../formula'`

- [ ] **Step 3: Implement formula generation**

Create `.github/actions/publish-homebrew/src/formula.ts`:

```typescript
/** A release asset for one platform/arch combination. */
export interface FormulaAsset {
  platform: "macos" | "linux";
  arch: "arm64" | "x64";
  url: string;
  sha256: string;
}

/**
 * Generate a Homebrew formula for the Soll CLI binary.
 *
 * The formula uses platform-specific `url` and `sha256` blocks to install
 * the correct prebuilt binary for the user's OS and architecture.
 */
export function generateFormula(
  name: string,
  version: string,
  assets: FormulaAsset[],
): string {
  const className = name.charAt(0).toUpperCase() + name.slice(1);

  const macosArm64 = assets.find(
    (a) => a.platform === "macos" && a.arch === "arm64",
  );
  const macosX64 = assets.find(
    (a) => a.platform === "macos" && a.arch === "x64",
  );
  const linuxX64 = assets.find(
    (a) => a.platform === "linux" && a.arch === "x64",
  );
  const linuxArm64 = assets.find(
    (a) => a.platform === "linux" && a.arch === "arm64",
  );

  return `class ${className} < Formula
  desc "Static import graph analyzer"
  homepage "https://github.com/marginallyuseful/soll"
  version "${version}"
  license :cannot_represent

  on_macos do
    if Hardware::CPU.arm?
      url "${macosArm64?.url}"
      sha256 "${macosArm64?.sha256}"
    end
    if Hardware::CPU.intel?
      url "${macosX64?.url}"
      sha256 "${macosX64?.sha256}"
    end
  end

  on_linux do
    if Hardware::CPU.arm?
      url "${linuxArm64?.url}"
      sha256 "${linuxArm64?.sha256}"
    end
    if Hardware::CPU.intel?
      url "${linuxX64?.url}"
      sha256 "${linuxX64?.sha256}"
    end
  end

  def install
    bin.install "${name}"
  end

  test do
    system "#{bin}/${name}", "--help"
  end
end
`;
}
```

- [ ] **Step 4: Run tests to verify they pass**

Run:
```bash
cd .github/actions && pnpm test -- --testPathPattern=formula
```
Expected: all tests PASS

- [ ] **Step 5: Write the action entry point**

Create `.github/actions/publish-homebrew/src/index.ts`:

```typescript
import * as core from "@actions/core";
import * as exec from "@actions/exec";
import { writeFileSync } from "fs";
import { join } from "path";
import { generateFormula, type FormulaAsset } from "./formula";

async function run(): Promise<void> {
  try {
    const version = core.getInput("version", { required: true });
    const assetsJson = core.getInput("assets", { required: true });
    const tapRepo = core.getInput("tap-repo") || "marginallyuseful/homebrew-tap";
    const token = core.getInput("token", { required: true });

    const assets: FormulaAsset[] = JSON.parse(assetsJson);
    const formula = generateFormula("soll", version, assets);

    core.info("Generated formula:");
    core.info(formula);

    // Clone the tap repo
    const tapDir = "homebrew-tap";
    await exec.exec("git", [
      "clone",
      `https://x-access-token:${token}@github.com/${tapRepo}.git`,
      tapDir,
      "--depth",
      "1",
    ]);

    // Write the formula
    const formulaPath = join(tapDir, "Formula", "soll.rb");
    writeFileSync(formulaPath, formula);

    // Commit and push
    await exec.exec("git", ["-C", tapDir, "add", "Formula/soll.rb"]);
    await exec.exec("git", [
      "-C",
      tapDir,
      "commit",
      "-m",
      `soll ${version}`,
    ]);
    await exec.exec("git", ["-C", tapDir, "push"]);

    core.info(`Updated ${tapRepo} to version ${version}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();
```

- [ ] **Step 6: Create the action definition**

Create `.github/actions/publish-homebrew/action.yml`:

```yaml
name: "Publish Soll Homebrew Formula"
description: "Update the Homebrew formula in marginallyuseful/homebrew-tap"

inputs:
  version:
    description: "Release version (counter number)"
    required: true
  assets:
    description: "JSON array of FormulaAsset objects ({platform, arch, url, sha256})"
    required: true
  tap-repo:
    description: "GitHub repo for the Homebrew tap"
    required: false
    default: "marginallyuseful/homebrew-tap"
  token:
    description: "GitHub token with write access to the tap repo"
    required: true

runs:
  using: "node20"
  main: "dist/index.js"
```

- [ ] **Step 7: Build and verify**

Run:
```bash
cd .github/actions && pnpm build
ls publish-homebrew/dist/index.js
```
Expected: `publish-homebrew/dist/index.js` exists

- [ ] **Step 8: Commit**

```bash
git add .github/actions/publish-homebrew/
git commit -m "feat: add publish-homebrew action with formula generation"
```

---

### Task 7: CI workflow

**Files:**
- Create: `.github/workflows/ci.yml`

- [ ] **Step 1: Create the workflow file**

Create `.github/workflows/ci.yml`:

```yaml
name: CI

on:
  push:
    branches: [main]
  pull_request:

permissions:
  contents: read

env:
  CARGO_TERM_COLOR: always

jobs:
  # ─── Scope check ──────────────────────────────────────────────────
  scope:
    runs-on: ubuntu-latest
    outputs:
      build-cli: ${{ steps.scope.outputs.build-cli }}
      build-napi: ${{ steps.scope.outputs.build-napi }}
      update-homebrew: ${{ steps.scope.outputs.update-homebrew }}
      publish-npm: ${{ steps.scope.outputs.publish-npm }}
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0

      - name: Determine base ref
        id: base
        run: |
          if [ "${{ github.event_name }}" = "pull_request" ]; then
            echo "ref=${{ github.event.pull_request.base.sha }}" >> "$GITHUB_OUTPUT"
          else
            # Find the latest release tag (highest number), or use first commit
            LATEST=$(git tag --sort=-v:refname | head -1)
            if [ -z "$LATEST" ]; then
              LATEST=$(git rev-list --max-parents=0 HEAD)
            fi
            echo "ref=$LATEST" >> "$GITHUB_OUTPUT"
          fi

      - uses: dtolnay/rust-toolchain@stable

      - uses: ./.github/actions/soll
        id: scope
        with:
          base-ref: ${{ steps.base.outputs.ref }}

  # ─── Build matrix ─────────────────────────────────────────────────
  build-cli:
    needs: scope
    if: needs.scope.outputs.build-cli == 'true'
    strategy:
      matrix:
        include:
          - target: aarch64-apple-darwin
            runner: macos-14
          - target: x86_64-apple-darwin
            runner: macos-13
          - target: x86_64-unknown-linux-gnu
            runner: ubuntu-latest
          - target: aarch64-unknown-linux-gnu
            runner: ubuntu-latest
          - target: x86_64-unknown-linux-musl
            runner: ubuntu-latest
          - target: aarch64-unknown-linux-musl
            runner: ubuntu-latest
    runs-on: ${{ matrix.runner }}
    steps:
      - uses: actions/checkout@v4

      - uses: dtolnay/rust-toolchain@stable
        with:
          targets: ${{ matrix.target }}

      - name: Install cargo-zigbuild
        if: contains(matrix.target, 'aarch64-unknown-linux') || contains(matrix.target, 'musl')
        run: pip3 install ziglang && cargo install cargo-zigbuild

      - name: Restore Rust cache
        uses: actions/cache@v4
        with:
          path: |
            ~/.cargo/registry
            ~/.cargo/git
            target/${{ matrix.target }}
          key: ${{ github.ref == 'refs/heads/main' && 'main' || 'pr' }}-cli-${{ matrix.target }}-${{ hashFiles('Cargo.lock') }}
          restore-keys: |
            ${{ github.ref == 'refs/heads/main' && 'main' || 'pr' }}-cli-${{ matrix.target }}-
            main-cli-${{ matrix.target }}-

      - uses: ./.github/actions/build-cli
        with:
          target: ${{ matrix.target }}

  build-napi:
    needs: scope
    if: needs.scope.outputs.build-napi == 'true'
    strategy:
      matrix:
        include:
          - target: aarch64-apple-darwin
            runner: macos-14
          - target: x86_64-apple-darwin
            runner: macos-13
          - target: x86_64-unknown-linux-gnu
            runner: ubuntu-latest
          - target: aarch64-unknown-linux-gnu
            runner: ubuntu-latest
          - target: x86_64-unknown-linux-musl
            runner: ubuntu-latest
          - target: aarch64-unknown-linux-musl
            runner: ubuntu-latest
    runs-on: ${{ matrix.runner }}
    steps:
      - uses: actions/checkout@v4

      - uses: dtolnay/rust-toolchain@stable
        with:
          targets: ${{ matrix.target }}

      - name: Install cargo-zigbuild
        if: contains(matrix.target, 'aarch64-unknown-linux') || contains(matrix.target, 'musl')
        run: pip3 install ziglang && cargo install cargo-zigbuild

      - name: Restore Rust cache
        uses: actions/cache@v4
        with:
          path: |
            ~/.cargo/registry
            ~/.cargo/git
            target/${{ matrix.target }}
          key: ${{ github.ref == 'refs/heads/main' && 'main' || 'pr' }}-napi-${{ matrix.target }}-${{ hashFiles('Cargo.lock') }}
          restore-keys: |
            ${{ github.ref == 'refs/heads/main' && 'main' || 'pr' }}-napi-${{ matrix.target }}-
            main-napi-${{ matrix.target }}-

      - uses: ./.github/actions/build-napi
        with:
          target: ${{ matrix.target }}

  # ─── PR preview ───────────────────────────────────────────────────
  preview-npm-pr:
    if: github.event_name == 'pull_request' && needs.scope.outputs.publish-npm == 'true'
    needs: [scope, build-napi]
    runs-on: ubuntu-latest
    permissions:
      packages: write
    steps:
      - uses: actions/checkout@v4

      - uses: actions/download-artifact@v4
        with:
          path: artifacts
          pattern: napi-*

      - uses: ./.github/actions/publish-npm
        with:
          mode: publish
          version: 0.0.0-pr.${{ github.event.number }}.${{ github.sha }}
          registry: https://npm.pkg.github.com
          tag: pr-${{ github.event.number }}
          artifacts-dir: artifacts
          index-js-path: crates/napi/index.js
          index-dts-path: crates/napi/index.d.ts
        env:
          NODE_AUTH_TOKEN: ${{ secrets.GITHUB_TOKEN }}

  preview-check-pr:
    if: github.event_name == 'pull_request'
    needs: [scope, build-cli, build-napi]
    runs-on: ubuntu-latest
    permissions:
      checks: write
    steps:
      - uses: actions/checkout@v4

      - name: Create preview check run
        uses: actions/github-script@v7
        with:
          script: |
            const hasCli = '${{ needs.scope.outputs.build-cli }}' === 'true';
            const hasNapi = '${{ needs.scope.outputs.publish-npm }}' === 'true';
            const runId = '${{ github.run_id }}';
            const prNum = '${{ github.event.number }}';
            const sha = '${{ github.sha }}';

            let summary = '## Preview Artifacts\n\n';

            if (hasCli) {
              summary += '### CLI\n```bash\ngh run download -R marginallyuseful/soll ' + runId + '\n```\n\n';
            }

            if (hasNapi) {
              const ver = `0.0.0-pr.${prNum}.${sha}`;
              summary += '### npm\n```bash\nnpm install @soll/native@' + ver + ' --registry=https://npm.pkg.github.com\n```\n\n';
            }

            if (!hasCli && !hasNapi) {
              summary = 'No artifacts affected by this PR.';
            }

            await github.rest.checks.create({
              owner: context.repo.owner,
              repo: context.repo.repo,
              name: 'Soll Preview',
              head_sha: sha,
              status: 'completed',
              conclusion: 'success',
              output: {
                title: 'Preview artifacts available',
                summary,
              },
            });

  # ─── Main: publish dev previews ───────────────────────────────────
  publish-npm-dev:
    if: github.ref == 'refs/heads/main' && needs.scope.outputs.publish-npm == 'true'
    needs: [scope, build-napi]
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - uses: actions/download-artifact@v4
        with:
          path: artifacts
          pattern: napi-*

      - uses: ./.github/actions/publish-npm
        with:
          mode: publish
          version: 0.0.0-dev.${{ github.sha }}
          registry: https://registry.npmjs.org
          tag: dev
          artifacts-dir: artifacts
          index-js-path: crates/napi/index.js
          index-dts-path: crates/napi/index.d.ts
        env:
          NODE_AUTH_TOKEN: ${{ secrets.NPM_TOKEN }}

  publish-cli-dev:
    if: github.ref == 'refs/heads/main' && needs.scope.outputs.build-cli == 'true'
    needs: [scope, build-cli]
    runs-on: ubuntu-latest
    permissions:
      contents: write
    steps:
      - uses: actions/checkout@v4

      - uses: actions/download-artifact@v4
        with:
          path: artifacts
          pattern: soll-*

      - name: Create dev prerelease
        uses: actions/github-script@v7
        with:
          script: |
            const fs = require('fs');
            const path = require('path');
            const sha = '${{ github.sha }}'.slice(0, 8);
            const tag = `dev-${sha}`;

            // Create tag
            await github.rest.git.createRef({
              owner: context.repo.owner,
              repo: context.repo.repo,
              ref: `refs/tags/${tag}`,
              sha: '${{ github.sha }}',
            });

            // Create prerelease
            const release = await github.rest.repos.createRelease({
              owner: context.repo.owner,
              repo: context.repo.repo,
              tag_name: tag,
              name: tag,
              prerelease: true,
              generate_release_notes: false,
            });

            // Upload each artifact directory's contents
            const artifactsDir = 'artifacts';
            const dirs = fs.readdirSync(artifactsDir);
            for (const dir of dirs) {
              const dirPath = path.join(artifactsDir, dir);
              if (!fs.statSync(dirPath).isDirectory()) continue;
              const files = fs.readdirSync(dirPath);
              for (const file of files) {
                const filePath = path.join(dirPath, file);
                const data = fs.readFileSync(filePath);
                await github.rest.repos.uploadReleaseAsset({
                  owner: context.repo.owner,
                  repo: context.repo.repo,
                  release_id: release.data.id,
                  name: file.startsWith('soll') ? file : `${dir}-${file}`,
                  data,
                });
              }
            }

  # ─── Main: release gate ───────────────────────────────────────────
  release-check:
    if: github.ref == 'refs/heads/main'
    needs: [scope, build-cli, build-napi, publish-npm-dev, publish-cli-dev]
    runs-on: ubuntu-latest
    permissions:
      checks: write
    steps:
      - name: Create release check run
        uses: actions/github-script@v7
        with:
          script: |
            const runUrl = `https://github.com/${context.repo.owner}/${context.repo.repo}/actions/runs/${{ github.run_id }}`;

            await github.rest.checks.create({
              owner: context.repo.owner,
              repo: context.repo.repo,
              name: 'Soll Release',
              head_sha: '${{ github.sha }}',
              status: 'completed',
              conclusion: 'action_required',
              output: {
                title: 'Ready to release',
                summary: `Dev previews published. [Approve release](${runUrl})`,
              },
              actions: [{
                label: 'Approve Release',
                description: 'Promote dev artifacts to release',
                identifier: 'approve-release',
              }],
            });

  request-release:
    if: github.ref == 'refs/heads/main'
    needs: [scope, build-cli, build-napi, publish-npm-dev, publish-cli-dev]
    runs-on: ubuntu-latest
    environment: release
    permissions:
      contents: write
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0

      - name: Determine next version
        id: version
        run: |
          LATEST=$(git tag --sort=-v:refname | grep -E '^[0-9]+$' | head -1)
          if [ -z "$LATEST" ]; then
            NEXT=1
          else
            NEXT=$((LATEST + 1))
          fi
          echo "counter=$NEXT" >> "$GITHUB_OUTPUT"
          echo "npm=1.${NEXT}.0" >> "$GITHUB_OUTPUT"

      - name: Promote CLI prerelease to full release
        uses: actions/github-script@v7
        with:
          script: |
            const sha = '${{ github.sha }}'.slice(0, 8);
            const devTag = `dev-${sha}`;
            const counter = '${{ steps.version.outputs.counter }}';

            // Find the dev prerelease
            const releases = await github.rest.repos.listReleases({
              owner: context.repo.owner,
              repo: context.repo.repo,
            });
            const devRelease = releases.data.find(r => r.tag_name === devTag);
            if (!devRelease) throw new Error(`Dev release ${devTag} not found`);

            // Update it: rename tag, mark as non-prerelease
            await github.rest.repos.updateRelease({
              owner: context.repo.owner,
              repo: context.repo.repo,
              release_id: devRelease.id,
              tag_name: counter,
              name: counter,
              prerelease: false,
            });

            // Create the counter tag
            await github.rest.git.createRef({
              owner: context.repo.owner,
              repo: context.repo.repo,
              ref: `refs/tags/${counter}`,
              sha: '${{ github.sha }}',
            });

            // Clean up dev tag
            try {
              await github.rest.git.deleteRef({
                owner: context.repo.owner,
                repo: context.repo.repo,
                ref: `tags/${devTag}`,
              });
            } catch { /* ignore if already gone */ }

      # Cache the soll binary for future scope-check bootstraps
      - uses: actions/download-artifact@v4
        with:
          name: soll-linux-x64-gnu
          path: soll-cache

      - uses: actions/cache/save@v4
        with:
          path: /usr/local/bin/soll
          key: soll-binary-${{ github.sha }}

  promote-npm:
    if: github.ref == 'refs/heads/main' && needs.scope.outputs.publish-npm == 'true'
    needs: [request-release]
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4

      - uses: ./.github/actions/publish-npm
        with:
          mode: promote
          version: unused
          from-version: 0.0.0-dev.${{ github.sha }}
          tag: latest
          registry: https://registry.npmjs.org
        env:
          NODE_AUTH_TOKEN: ${{ secrets.NPM_TOKEN }}

  promote-homebrew:
    if: github.ref == 'refs/heads/main' && needs.scope.outputs.update-homebrew == 'true'
    needs: [request-release]
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0

      - name: Determine version and build assets JSON
        id: assets
        uses: actions/github-script@v7
        with:
          script: |
            const counter = '${{ needs.request-release.outputs.counter || '1' }}';

            // Get the release to find asset URLs
            const releases = await github.rest.repos.listReleases({
              owner: context.repo.owner,
              repo: context.repo.repo,
            });
            const release = releases.data.find(r => r.tag_name === counter);
            if (!release) throw new Error(`Release ${counter} not found`);

            const findAsset = (name) => {
              const asset = release.assets.find(a => a.name.includes(name));
              return asset?.browser_download_url ?? '';
            };

            // Download checksum files from the release and extract SHA256 values
            const getChecksum = async (artifactName) => {
              const checksumAsset = release.assets.find(a => a.name === `${artifactName}-sha256.txt`);
              if (!checksumAsset) return '';
              const resp = await fetch(checksumAsset.browser_download_url);
              const text = await resp.text();
              return text.trim().split(/\s+/)[0];
            };

            const assets = [
              { platform: 'macos', arch: 'arm64', url: findAsset('darwin-arm64'), sha256: await getChecksum('soll-darwin-arm64') },
              { platform: 'macos', arch: 'x64', url: findAsset('darwin-x64'), sha256: await getChecksum('soll-darwin-x64') },
              { platform: 'linux', arch: 'x64', url: findAsset('linux-x64-gnu'), sha256: await getChecksum('soll-linux-x64-gnu') },
              { platform: 'linux', arch: 'arm64', url: findAsset('linux-arm64-gnu'), sha256: await getChecksum('soll-linux-arm64-gnu') },
            ];

            core.setOutput('version', counter);
            core.setOutput('assets', JSON.stringify(assets));

      - uses: actions/create-github-app-token@v1
        id: app-token
        with:
          app-id: ${{ secrets.SOLL_CI_APP_ID }}
          private-key: ${{ secrets.SOLL_CI_APP_KEY }}
          repositories: homebrew-tap

      - uses: ./.github/actions/publish-homebrew
        with:
          version: ${{ steps.assets.outputs.version }}
          assets: ${{ steps.assets.outputs.assets }}
          token: ${{ steps.app-token.outputs.token }}

  # ─── Post-release: update check ──────────────────────────────────
  release-check-update:
    if: github.ref == 'refs/heads/main'
    needs: [request-release, promote-npm, promote-homebrew]
    runs-on: ubuntu-latest
    permissions:
      checks: write
    steps:
      - name: Update release check to success
        uses: actions/github-script@v7
        with:
          script: |
            // Find the existing "Soll Release" check run and update it
            const checks = await github.rest.checks.listForRef({
              owner: context.repo.owner,
              repo: context.repo.repo,
              ref: '${{ github.sha }}',
              check_name: 'Soll Release',
            });

            if (checks.data.total_count > 0) {
              const checkRun = checks.data.check_runs[0];
              await github.rest.checks.update({
                owner: context.repo.owner,
                repo: context.repo.repo,
                check_run_id: checkRun.id,
                status: 'completed',
                conclusion: 'success',
                output: {
                  title: 'Released',
                  summary: 'All artifacts promoted successfully.',
                },
              });
            }
```

- [ ] **Step 2: Verify YAML is syntactically valid**

Run:
```bash
python3 -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml'))"
```
Expected: no error

- [ ] **Step 3: Commit**

```bash
git add .github/workflows/ci.yml
git commit -m "feat: add ci.yml with PR preview + main build + gated release"
```

---

### Task 8: Setup guide and Homebrew tap scaffold

**Files:**
- Create: `docs/guides/ci-setup.md`

- [ ] **Step 1: Write the setup guide**

Create `docs/guides/ci-setup.md`:

```markdown
# CI/CD Setup Guide

Manual steps required to enable the CI/CD pipeline.

## 1. Create the GitHub App "Soll CI"

1. Go to https://github.com/organizations/marginallyuseful/settings/apps/new
2. Name: `Soll CI`
3. Homepage URL: `https://github.com/marginallyuseful/soll`
4. Webhook: uncheck "Active" (we don't need webhooks)
5. Permissions:
   - Repository permissions:
     - Checks: Read & Write
     - Contents: Read & Write
     - Packages: Read & Write
     - Actions: Read-only
   - Subscribe to events: none
6. Where can this app be installed? "Only on this account"
7. Create the app, note the App ID
8. Generate a private key, download the `.pem` file

Install the app on both `marginallyuseful/soll` and `marginallyuseful/homebrew-tap`.

## 2. Create the Homebrew tap repository

1. Create `marginallyuseful/homebrew-tap` on GitHub (private or public)
2. Add a `Formula/` directory with an empty `.gitkeep`
3. Add a README:

```
# Homebrew Tap

brew tap marginallyuseful/tap
brew install soll
```

## 3. Configure the "release" deployment environment

1. Go to https://github.com/marginallyuseful/soll/settings/environments
2. Create environment: `release`
3. Required reviewers: add yourself
4. Deployment branches: "Selected branches" → `main` only

## 4. Add repository secrets

Go to https://github.com/marginallyuseful/soll/settings/secrets/actions

| Secret | Value |
| --- | --- |
| `SOLL_CI_APP_ID` | The GitHub App's App ID |
| `SOLL_CI_APP_KEY` | The GitHub App's private key (full `.pem` contents) |
| `NPM_TOKEN` | npm access token with publish permission for `@soll` scope |

## 5. Reserve the `@soll` npm scope

```bash
npm login
npm init --scope=@soll
```

Create and publish a placeholder for the scope if not already owned.

## 6. Verify

Push a change to a PR and verify:
- scope-check runs and determines affected artifacts
- build matrix runs for affected targets
- preview check run appears with install instructions

Merge to main and verify:
- dev npm packages published
- dev GitHub prerelease created
- "Soll Release" check run shows with Details link
- Approving the deployment promotes artifacts
```

- [ ] **Step 2: Commit**

```bash
git add docs/guides/ci-setup.md
git commit -m "docs: add CI/CD setup guide for GitHub App, tap, and secrets"
```

---

## Build all dist bundles

After all tasks are committed, build all action bundles:

```bash
cd .github/actions && pnpm install && pnpm build
git add .github/actions/*/dist/
git commit -m "build: bundle all action dist files"
```
