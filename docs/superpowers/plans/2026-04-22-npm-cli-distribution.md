# npm CLI Distribution Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Publish the `soll` CLI binary as `@marginallyuseful/soll-cli` on npm using platform-specific optional dependencies.

**Architecture:** Generalize the existing `publish-npm` action with a "product" concept (`native` vs `cli`). Add a new `publish-npm-cli` CI job that downloads `build-cli` artifacts and calls the same action with `product: cli`. The root package contains a thin JS shim that resolves and execs the platform-specific binary.

**Tech Stack:** TypeScript (GitHub Actions), npm platform resolution (os/cpu/libc + optionalDependencies)

**Spec:** `docs/superpowers/specs/2026-04-22-npm-cli-distribution-design.md`

---

### File map

| Action | File | Responsibility |
|--------|------|----------------|
| Modify | `.github/actions/publish-npm/src/packages.ts` | Add `ProductKind` type, update generators for CLI product |
| Modify | `.github/actions/publish-npm/src/__tests__/packages.test.ts` | Tests for CLI product generation |
| Modify | `.github/actions/publish-npm/src/index.ts` | Handle `product` input, CLI artifact mapping, bin.mjs generation |
| Modify | `.github/actions/publish-npm/action.yml` | Add `product` input |
| Modify | `.github/workflows/ci.yml` | Add `publish-npm-cli` job |

---

### Task 1: Add CLI product support to `packages.ts`

**Files:**
- Modify: `.github/actions/publish-npm/src/packages.ts`
- Modify: `.github/actions/publish-npm/src/__tests__/packages.test.ts`

- [ ] **Step 1: Write failing tests for CLI platform package generation**

Add to `.github/actions/publish-npm/src/__tests__/packages.test.ts`, inside the `generatePlatformPackageJson` describe block, after the existing tests:

```typescript
it("generates correct darwin CLI package", () => {
  const pkg = generatePlatformPackageJson(
    "@marginallyuseful",
    "soll-cli",
    "1.1.0",
    darwinArm64,
    "cli",
  );
  expect(pkg.name).toBe("@marginallyuseful/soll-cli-darwin-arm64");
  expect(pkg.version).toBe("1.1.0");
  expect(pkg.os).toEqual(["darwin"]);
  expect(pkg.cpu).toEqual(["arm64"]);
  expect(pkg).not.toHaveProperty("libc");
  expect(pkg.main).toBe("soll");
  expect(pkg.files).toEqual(["soll"]);
});

it("generates correct linux CLI package with libc field", () => {
  const pkg = generatePlatformPackageJson(
    "@marginallyuseful",
    "soll-cli",
    "1.2.0",
    linuxX64Gnu,
    "cli",
  );
  expect(pkg.name).toBe("@marginallyuseful/soll-cli-linux-x64-gnu");
  expect(pkg.libc).toEqual(["glibc"]);
  expect(pkg.main).toBe("soll");
  expect(pkg.files).toEqual(["soll"]);
});
```

- [ ] **Step 2: Write failing tests for CLI root package generation**

Add to the same test file, inside the `generateRootPackageJson` describe block, after the existing tests:

```typescript
it("generates CLI root package with bin entry", () => {
  const pkg = generateRootPackageJson(
    "@marginallyuseful",
    "soll-cli",
    "1.3.0",
    PLATFORM_TARGETS,
    "cli",
  );
  expect(pkg.name).toBe("@marginallyuseful/soll-cli");
  expect(pkg.version).toBe("1.3.0");
  expect(pkg.bin).toEqual({ soll: "bin.mjs" });
  expect(pkg.files).toEqual(["bin.mjs"]);
  expect(pkg).not.toHaveProperty("main");
  expect(pkg).not.toHaveProperty("types");
  expect(pkg.optionalDependencies).toEqual({
    "@marginallyuseful/soll-cli-darwin-arm64": "1.3.0",
    "@marginallyuseful/soll-cli-linux-x64-gnu": "1.3.0",
    "@marginallyuseful/soll-cli-linux-arm64-gnu": "1.3.0",
  });
});

it("generates native root package unchanged when kind is native", () => {
  const pkg = generateRootPackageJson(
    "@marginallyuseful",
    "soll-native",
    "1.1.0",
    PLATFORM_TARGETS,
    "native",
  );
  expect(pkg.main).toBe("index.js");
  expect(pkg.types).toBe("index.d.ts");
  expect(pkg.files).toContain("index.js");
  expect(pkg.files).toContain("index.d.ts");
  expect(pkg).not.toHaveProperty("bin");
});
```

- [ ] **Step 3: Run tests to verify they fail**

Run: `cd .github/actions && bun test packages`
Expected: FAIL — `generatePlatformPackageJson` and `generateRootPackageJson` don't accept the `kind` parameter.

- [ ] **Step 4: Add `ProductKind` type and update `generatePlatformPackageJson`**

In `.github/actions/publish-npm/src/packages.ts`, add the type and update the function:

```typescript
/** Product kind: "native" for Node.js bindings, "cli" for standalone binary. */
export type ProductKind = "native" | "cli";
```

Update `generatePlatformPackageJson` signature and body:

```typescript
export function generatePlatformPackageJson(
  scope: string,
  baseName: string,
  version: string,
  target: PlatformTarget,
  kind: ProductKind = "native",
): Record<string, unknown> {
  const file = kind === "cli" ? "soll" : `${baseName}.${target.name}.node`;
  const pkg: Record<string, unknown> = {
    name: `${scope}/${baseName}-${target.name}`,
    version,
    os: [target.os],
    cpu: [target.cpu],
    main: file,
    files: [file],
    license: "LicenseRef-Proprietary",
  };
  if (target.libc) {
    pkg.libc = [target.libc];
  }
  return pkg;
}
```

- [ ] **Step 5: Update `generateRootPackageJson`**

Update signature and body:

```typescript
export function generateRootPackageJson(
  scope: string,
  baseName: string,
  version: string,
  targets: readonly PlatformTarget[],
  kind: ProductKind = "native",
): Record<string, unknown> {
  const optionalDependencies: Record<string, string> = {};
  for (const target of targets) {
    optionalDependencies[`${scope}/${baseName}-${target.name}`] = version;
  }
  if (kind === "cli") {
    return {
      name: `${scope}/${baseName}`,
      version,
      bin: { soll: "bin.mjs" },
      files: ["bin.mjs"],
      optionalDependencies,
      license: "LicenseRef-Proprietary",
    };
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

- [ ] **Step 6: Update exports in packages.ts**

Add `ProductKind` to the module exports. It is already exported via the `export type` declaration.

- [ ] **Step 7: Run tests to verify they pass**

Run: `cd .github/actions && bun test packages`
Expected: All tests PASS.

- [ ] **Step 8: Commit**

```bash
git add .github/actions/publish-npm/src/packages.ts .github/actions/publish-npm/src/__tests__/packages.test.ts
git commit -m "feat(publish-npm): add CLI product support to package generators"
```

---

### Task 2: Add CLI product support to `index.ts` and `action.yml`

**Files:**
- Modify: `.github/actions/publish-npm/src/index.ts`
- Modify: `.github/actions/publish-npm/action.yml`

- [ ] **Step 1: Add `product` input to `action.yml`**

Add after the `provenance` input in `.github/actions/publish-npm/action.yml`:

```yaml
  product:
    description: "'native' for NAPI bindings, 'cli' for standalone binary"
    required: false
    default: "native"
```

Update the `description` field at the top:

```yaml
description: "Publish or promote @marginallyuseful npm platform packages (NAPI bindings or CLI binary)"
```

- [ ] **Step 2: Add bin.mjs generation function to `index.ts`**

Add this function before the `run()` function in `.github/actions/publish-npm/src/index.ts`:

```typescript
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
```

- [ ] **Step 3: Update `run()` function to handle `product` input**

In `.github/actions/publish-npm/src/index.ts`, update the `run()` function. Import `ProductKind` from packages:

```typescript
import { generatePlatformPackageJson, generateRootPackageJson, PLATFORM_TARGETS, type ProductKind } from "./packages";
```

After reading existing inputs, add:

```typescript
const product = (core.getInput("product") || "native") as ProductKind;
const baseName = product === "cli" ? "soll-cli" : "soll-native";
```

Remove the hardcoded `const baseName = "soll-native";` and `const scope = "@marginallyuseful";` — keep `scope`, remove `baseName`.

Update the `promote` block to use the dynamic `baseName`:

```typescript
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
```

Update the publish block for platform packages. Replace the file copy logic:

```typescript
for (const target of PLATFORM_TARGETS) {
  const pkgDir = join("npm-staging", `${baseName}-${target.name}`);
  mkdirSync(pkgDir, { recursive: true });

  const pkgJson = generatePlatformPackageJson(scope, baseName, version, target, product);
  writeFileSync(join(pkgDir, "package.json"), JSON.stringify(pkgJson, null, 2));

  if (product === "cli") {
    copyFileSync(join(artifactsDir, `soll-${target.name}`, "soll"), join(pkgDir, "soll"));
  } else {
    const nodeFile = `${baseName}.${target.name}.node`;
    copyFileSync(join(artifactsDir, `napi-${target.name}`, nodeFile), join(pkgDir, nodeFile));
  }

  await npmPublish(pkgDir, registry, tag, provenance);
  core.info(`Published ${pkgJson.name}@${version}`);
}
```

Update the root package publish block:

```typescript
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
```

For the `native` product, `indexJsPath` and `indexDtsPath` are still read from inputs. For `cli`, they are unused. Guard the input reads:

```typescript
const artifactsDir = core.getInput("artifacts-dir", { required: true });
const indexJsPath = product === "native" ? core.getInput("index-js-path", { required: true }) : "";
const indexDtsPath = product === "native" ? core.getInput("index-dts-path", { required: true }) : "";
```

- [ ] **Step 4: Run existing tests to verify no regressions**

Run: `cd .github/actions && bun test packages`
Expected: All tests PASS (existing tests pass the default `kind` parameter).

- [ ] **Step 5: Build the action**

Run: `cd .github/actions && bun run build`
Expected: All actions build successfully.

- [ ] **Step 6: Commit**

```bash
git add .github/actions/publish-npm/src/index.ts .github/actions/publish-npm/action.yml .github/actions/publish-npm/dist/
git commit -m "feat(publish-npm): handle product input for CLI binary publishing"
```

---

### Task 3: Add `publish-npm-cli` job to CI workflow

**Files:**
- Modify: `.github/workflows/ci.yml`

- [ ] **Step 1: Add `publish-npm-cli` job**

Insert the following job after the `publish-npm` job (before `publish-homebrew`) in `.github/workflows/ci.yml`:

```yaml
  # ─── Publish npm CLI ────────────────────────────────────────────────
  publish-npm-cli:
    needs: [scope, check-crates, build-cli]
    if: |
      !cancelled() &&
      needs.check-crates.result != 'failure' &&
      needs.build-cli.result == 'success' && (
        contains(needs.scope.outputs.affected-files || '', '"crates/cli/') ||
        contains(needs.scope.outputs.changed-files || '', '"Cargo.lock"') ||
        contains(fromJSON(needs.scope.outputs.affected-jobs || '[]'), 'publish-npm-cli') ||
        contains(fromJSON(needs.scope.outputs.affected-jobs || '[]'), '*') ||
        inputs.publish-npm == true
      )
    runs-on: blacksmith-4vcpu-ubuntu-2404
    permissions:
      contents: read
      packages: write
    steps:
      - uses: actions/checkout@v6
        with:
          fetch-depth: 1

      - uses: actions/download-artifact@v8
        with:
          path: artifacts
          pattern: soll-*

      - name: Determine version and registry
        id: config
        run: |
          SHA=$(echo "${{ github.sha }}" | cut -c1-8)
          if [ "${{ github.event_name }}" = "pull_request" ]; then
            echo "version=0.0.0-pr.${{ github.event.number }}.${SHA}" >> "$GITHUB_OUTPUT"
            echo "registry=https://npm.pkg.github.com" >> "$GITHUB_OUTPUT"
            echo "tag=pr-${{ github.event.number }}" >> "$GITHUB_OUTPUT"
          else
            echo "version=0.0.1-${SHA}" >> "$GITHUB_OUTPUT"
            echo "registry=https://registry.npmjs.org" >> "$GITHUB_OUTPUT"
            echo "tag=latest" >> "$GITHUB_OUTPUT"
          fi

      - name: Configure npm registry
        run: |
          if [ "${{ github.event_name }}" = "pull_request" ]; then
            npm config set //npm.pkg.github.com/:_authToken "${{ secrets.GITHUB_TOKEN }}"
          else
            npm config set //registry.npmjs.org/:_authToken "${{ secrets.NPM_TOKEN }}"
          fi

      - uses: ./.github/actions/publish-npm
        with:
          mode: publish
          product: cli
          version: ${{ steps.config.outputs.version }}
          registry: ${{ steps.config.outputs.registry }}
          tag: ${{ steps.config.outputs.tag }}
          artifacts-dir: artifacts
        env:
          NODE_AUTH_TOKEN: ${{ github.event_name == 'pull_request' && secrets.GITHUB_TOKEN || secrets.NPM_TOKEN }}
```

Note: no `bun install`, no TypeScript build, no mise setup, no workspace package publishing step. The action runs with just Node.js (provided by the runner) and the downloaded CLI artifacts.

- [ ] **Step 2: Verify workflow syntax**

Run: `cd .github/workflows && cat ci.yml | head -1`
Expected: The file parses correctly (no YAML syntax errors). GitHub Actions will validate fully on push.

- [ ] **Step 3: Commit**

```bash
git add .github/workflows/ci.yml
git commit -m "ci: add publish-npm-cli job for npm CLI binary distribution"
```

---

### Task 4: Build dist and final verification

**Files:**
- Modify: `.github/actions/publish-npm/dist/index.js` (rebuilt)

- [ ] **Step 1: Run full test suite**

Run: `cd .github/actions && bun test`
Expected: All tests PASS.

- [ ] **Step 2: Build all actions**

Run: `cd .github/actions && bun run build`
Expected: All actions build successfully, including the updated `publish-npm/dist/index.js`.

- [ ] **Step 3: Verify the built dist includes CLI product handling**

Run: `grep "soll-cli" .github/actions/publish-npm/dist/index.js`
Expected: Matches found — the built dist contains the CLI product logic.

- [ ] **Step 4: Run cargo xtask verify**

Run: `cargo xtask verify`
Expected: All checks pass (fmt, clippy, nextest, bun format/build/typecheck/test).

- [ ] **Step 5: Commit dist if changed**

```bash
git add .github/actions/publish-npm/dist/
git commit -m "chore: rebuild publish-npm action dist"
```
