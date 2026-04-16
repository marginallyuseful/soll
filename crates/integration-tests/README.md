# soll-integration-tests

End-to-end integration tests against real open-source repositories.

## Why this crate exists

Unit tests validate individual crates in isolation. Integration tests validate that the full pipeline — discovery, parsing, resolution, graph building, affected-set computation — produces correct results against real-world codebases.

## What it tests

| Test suite | Repos / scenarios |
|---|---|
| **OSS repos** | Effect-TS, Turborepo, Radix UI, tRPC, and others |
| **Jest config** | Config dependency propagation (globalSetup, transform, setupFiles) |
| **Vitest config** | Vitest-specific config propagation |
| **Bun config** | Bun test integration scenarios |
| **Kotlin** | spring-petclinic affected-set smoke tests |
| **PHP** | PHP-specific resolution and parsing |
| **Rust dogfood** | Soll's own crates + TypeScript bindings |
| **Parser patterns** | Edge cases in lexical analysis |

OSS repos are cloned as blobless checkouts to `.repo-cache/` and reused across runs.

## How to develop

```bash
# Run all integration tests:
cargo nextest run -p soll-integration-tests

# Run a specific suite:
cargo nextest run -p soll-integration-tests --filter oss_repos

# Run as part of post-plan verification:
cargo xtask verify --post-plan
```

Integration tests are slower than unit tests and depend on network access for the initial clone. They run during `--post-plan` verification, not on every `cargo xtask verify`.
