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
                           
scope ──── perf-gate ──── (PR, if crates/ affected)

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
- `cargo clippy --workspace --all-targets -- -D warnings`
- Builds `nextest-soll` binary
- Runs `cargo nextest-soll --base <base-ref>` (scoped to affected tests)

### 3. perf-gate (PR, if crates/ or Cargo.lock affected)

Guards the `soll affected` latency budget: 0.5 s warm, one changed file, ~11000 `.ts`/`.tsx` files, on a developer Mac.

- Builds the PR and the base (`pull_request.base.sha`) `soll` in release mode, each in its own target dir
- Checks out a pinned public monorepo (`scripts/lib/perf-gate-fixture.json`: repo, commit, changed file) shallowly; the checkout is cached by `actions/cache`
- Per binary: `soll diagnose --write`, one warm-up run, then 7 timed runs of `soll affected --changed <file>`, alternating main and PR
- Fails when the PR median exceeds main's by more than 10 % and 30 ms, or exceeds 500 ms times the runner factor
- Runner factor: main's median on the runner divided by `referenceMs` in the fixture file (main's median on a developer Mac), never below 1. It is printed in the job summary with the main / PR / delta / budget table

A further case runs after the committed and uncommitted-edit series. It generates a repository of 3,000 test files with 70 string literals each and 10,000 source files (`scripts/lib/perf-gate-literals.ts`), commits it, makes one uncommitted edit of a source file and stages one new source file. The staged file stops `soll affected` from reusing the cached graph (overlay), so the dirty run builds the graph with the reducers; the case stops with a setup error when `timing.overlayFallback` is null. The case fails when the PR median exceeds main's by more than 10 % and 60 ms, because the reducers of the PR resolve 210,000 literals that main does not read. The budget is 500 ms times the runner factor of the first case. Use `--literals-packages 0` to skip it.

Run it outside Actions with `bun scripts/perf-gate.ts --main-bin <soll> --pr-bin <soll>`. When the reference Mac changes, re-measure main there and update `referenceMs`.

### 4. build-cli (if cli affected)

Matrix: macOS arm64, macOS x64, Linux x64 GNU, Linux arm64 GNU.

Builds the `soll` binary for each target. Caches cargo registry + target directory.

### 5. build-napi (if napi affected)

Same platform matrix as build-cli. Builds the `.node` native module. Caches cargo registry + target directory.

### 6. check-packages (if packages/ affected)

Needs build-napi artifacts. Downloads napi binaries, then runs:
- `bun run format:check`
- `bun run --filter './packages/*' build`
- typecheck
- test

### 7. publish-npm (main or manual)

Needs check-crates + build-napi + check-packages.

- PR builds: version `0.0.0-pr.X.SHA`, published to GitHub Packages
- Main builds: version `0.0.1-SHA`, published to npmjs
- Publishes `@soll/native` + all workspace packages

### 8. publish-npm-cli (main or manual)

Needs check-crates + build-cli. Publishes CLI binary to npm.

### 9. publish-homebrew (main only)

Needs check-crates + build-cli. Downloads CLI artifacts, computes SHA256, updates Homebrew tap formula via GitHub App token.

### 10. deploy-site-preview / deploy-site-production

Preview: PR only, if `sites/landing/` affected. Creates Vercel preview deployment + check run with URL.
Production: main push or manual trigger. Deploys to Vercel production.

## Infrastructure

- **Sticky disk cache**: mise tools, cargo registry, build artifacts (Linux runners)
- **Concurrency**: publish group with `cancel-in-progress: false`
- **Environment**: `CARGO_TERM_COLOR=always`, `FORCE_JAVASCRIPT_ACTIONS_TO_NODE24=true`
- **Custom action**: `.github/actions/soll-checkout` wraps `actions/checkout` (synced to `marginallyuseful/actions`)
