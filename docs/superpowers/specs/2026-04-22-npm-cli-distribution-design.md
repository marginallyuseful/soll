# Distribute soll CLI via npm as `@marginallyuseful/soll-cli`

## Goal

Publish the `soll` CLI binary as an npm package so users can install it with `npm install -g @marginallyuseful/soll-cli`. Uses pure npm platform resolution (os/cpu/libc fields and optionalDependencies) with no postinstall scripts.

## Package structure

Four new npm packages, mirroring the existing `soll-native` pattern:

| Package | Contents |
|---------|----------|
| `@marginallyuseful/soll-cli-darwin-arm64` | `soll` binary; `os: ["darwin"]`, `cpu: ["arm64"]` |
| `@marginallyuseful/soll-cli-linux-x64-gnu` | `soll` binary; `os: ["linux"]`, `cpu: ["x64"]`, `libc: ["glibc"]` |
| `@marginallyuseful/soll-cli-linux-arm64-gnu` | `soll` binary; `os: ["linux"]`, `cpu: ["arm64"]`, `libc: ["glibc"]` |
| `@marginallyuseful/soll-cli` | `bin.mjs` shim + `optionalDependencies` on the three above |

### Root package.json

```json
{
  "name": "@marginallyuseful/soll-cli",
  "version": "<version>",
  "bin": { "soll": "bin.mjs" },
  "files": ["bin.mjs"],
  "optionalDependencies": {
    "@marginallyuseful/soll-cli-darwin-arm64": "<version>",
    "@marginallyuseful/soll-cli-linux-x64-gnu": "<version>",
    "@marginallyuseful/soll-cli-linux-arm64-gnu": "<version>"
  },
  "license": "LicenseRef-Proprietary"
}
```

### Platform package.json (example: darwin-arm64)

```json
{
  "name": "@marginallyuseful/soll-cli-darwin-arm64",
  "version": "<version>",
  "os": ["darwin"],
  "cpu": ["arm64"],
  "main": "soll",
  "files": ["soll"],
  "license": "LicenseRef-Proprietary"
}
```

## bin.mjs shim

A thin JS entry point (~10 lines) generated inline by the publish action. No separate source file needed.

Logic:
1. Map `process.platform` + `process.arch` to the platform package name (e.g. `darwin` + `arm64` -> `@marginallyuseful/soll-cli-darwin-arm64`).
2. Resolve the binary path via `require.resolve` (or `import.meta.resolve` + `fileURLToPath`): `@marginallyuseful/soll-cli-<platform>/soll`.
3. `execFileSync(binaryPath, process.argv.slice(2), { stdio: "inherit" })`.
4. Exit with the child's exit code.
5. If no matching platform package is found, print an error naming the unsupported `platform/arch` and exit 1.

No signal forwarding, no postinstall, no download. Pure resolution and exec.

## Changes to `publish-npm` action

### `packages.ts`

Generalize with a "product" concept:

- Add a `Product` type: `{ baseName: string; kind: "napi" | "cli" }`.
- `generatePlatformPackageJson` — for `cli` products, `main` and `files` list the raw binary (`soll`) instead of a `.node` file.
- `generateRootPackageJson` — for `cli` products, emit `bin: { "soll": "bin.mjs" }` and list `bin.mjs` in `files` instead of `index.js`/`index.d.ts`.
- `PLATFORM_TARGETS` stays unchanged (shared between both products).

### `index.ts`

Add a `product` input (`"native"` or `"cli"`, default `"native"`):

- **`native` mode** (default): identical to current behavior. Copies `.node` files, uses `index-js-path`/`index-dts-path` inputs.
- **`cli` mode**: copies the `soll` binary from `soll-darwin-arm64/soll` (etc.) artifacts into each platform package. Generates the `bin.mjs` shim inline and writes it into the root package. The `index-js-path`/`index-dts-path` inputs are not required.

The `bin.mjs` content is generated as a string template in `index.ts`.

### `action.yml`

New optional `product` input with default `"native"`. Existing call site needs no changes.

## CI workflow changes

### New `publish-npm-cli` job in `ci.yml`

Parallel to the existing `publish-npm` job:

- **`needs`**: `[scope, check-crates, build-cli]`
- **Trigger condition**: affected files in `crates/cli/`, `Cargo.lock` changed, `publish-npm` dispatch input is true, or `affected-jobs` contains `publish-npm-cli` or `*`.
- **Artifact download**: `soll-*` pattern (from `build-cli`).
- **Version/registry config**: same logic as `publish-npm` (PR -> GitHub Packages, main -> npmjs.org).
- **Action call**: `.github/actions/publish-npm` with `product: cli`, `artifacts-dir` pointing to the downloaded CLI artifacts.
- **No `bun install` or TypeScript build** needed.
- **No workspace package publishing step** — no downstream packages depend on `soll-cli`.

## What doesn't change

- **`build-cli` action** — already produces artifacts named `soll-darwin-arm64`, `soll-linux-x64-gnu`, `soll-linux-arm64-gnu` with the binary at `<artifact>/soll`.
- **`build-napi` action** — untouched.
- **`publish-homebrew`** — untouched.
- **`soll-native` packages** — existing `publish-npm` call site passes `product: native` (or omits it, using the default). Behavior identical.
- **`PLATFORM_TARGETS`** — shared, unchanged.
- **Versioning** — same `0.0.0-pr.<#>.<SHA>` (PR) / `0.0.1-<SHA>` (main) strategy, same registries.

## Platforms

Matches existing build matrix:
- `darwin-arm64` (macOS Apple Silicon)
- `linux-x64-gnu` (Linux x86_64, glibc)
- `linux-arm64-gnu` (Linux ARM64, glibc)
