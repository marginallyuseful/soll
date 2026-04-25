# CI Pipeline

All CI is in `.github/workflows/ci.yml`. Jobs are conditional on `soll affected` scope output — unchanged areas skip their jobs entirely.

## Job graph

```
scope ──┬── check-crates ──┬── publish-npm ──────── (main/input)
        │                  │
        ├── build-cli ─────┤── publish-npm-cli ──── (main/input)
        │                  │
        ├── build-napi ────┤── publish-homebrew ─── (main only)
        │                  │
        └── check-packages ┘
                           
scope ──┬── deploy-site-preview ──── (PR, if sites/landing/ affected)
        └── deploy-site-production ── (main/input)
```

## Jobs

### 1. scope (always runs)

Determines which downstream jobs run. Outputs: `affected-files`, `changed-files`, `affected-jobs`.

- Checks out code, installs mise
- Mounts sticky disk cache for mise
- Runs `soll` scope check
- Checks generated file freshness with `soll check generated --strict`

### 2. check-crates (if crates/ affected)

- `cargo fmt --check`
- `cargo clippy -- -D warnings`
- Builds `nextest-soll` binary
- Runs `cargo nextest-soll --base <base-ref>` (scoped to affected tests)

### 3. build-cli (if cli affected)

Matrix: macOS arm64, macOS x64, Linux x64 GNU, Linux arm64 GNU.

Builds the `soll` binary for each target. Caches cargo registry + target directory.

### 4. build-napi (if napi affected)

Same platform matrix as build-cli. Builds the `.node` native module. Caches cargo registry + target directory.

### 5. check-packages (if packages/ affected)

Needs build-napi artifacts. Downloads napi binaries, then runs:
- `bun run format:check`
- `bun run --filter './packages/*' build`
- typecheck
- test

### 6. publish-npm (main or manual)

Needs check-crates + build-napi + check-packages.

- PR builds: version `0.0.0-pr.X.SHA`, published to GitHub Packages
- Main builds: version `0.0.1-SHA`, published to npmjs
- Publishes `@soll/native` + all workspace packages

### 7. publish-npm-cli (main or manual)

Needs check-crates + build-cli. Publishes CLI binary to npm.

### 8. publish-homebrew (main only)

Needs check-crates + build-cli. Downloads CLI artifacts, computes SHA256, updates Homebrew tap formula via GitHub App token.

### 9. deploy-site-preview / deploy-site-production

Preview: PR only, if `sites/landing/` affected. Creates Vercel preview deployment + check run with URL.
Production: main push or manual trigger. Deploys to Vercel production.

## Infrastructure

- **Sticky disk cache**: mise tools, cargo registry, build artifacts (Linux runners)
- **Concurrency**: publish group with `cancel-in-progress: false`
- **Environment**: `CARGO_TERM_COLOR=always`, `FORCE_JAVASCRIPT_ACTIONS_TO_NODE24=true`
- **Custom action**: `.github/actions/soll-checkout` wraps `actions/checkout` (synced to `marginallyuseful/actions`)
