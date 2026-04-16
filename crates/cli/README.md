# soll-cli

The `soll` binary — Soll's command-line interface.

**User guide:** see the [getting started guide](../../docs/guides/getting-started.md) for install and usage.

## Why this crate exists

Provides the user-facing entry point for Soll's affected-set computation. The `soll affected` sub-command accepts changed source files and optional lockfile flags, then outputs the affected set as JSON.

## Architecture position

```
cli crate (soll binary)
    │
    ├── soll-graph   — AffectedSet::compute_with_deps
    ├── soll-lockfile — parse → hash → diff pipeline
    └── soll-core    — Vfs, FileId
```

## How to use

```bash
# Source-file-only affected set:
soll affected --changed src/a.ts src/b.ts

# Include lockfile changes (explicit old/new):
soll affected --changed src/a.ts \
  --lockfile-old pnpm-lock.yaml.bak \
  --lockfile-new pnpm-lock.yaml

# Diff lockfile against git HEAD:
soll affected --changed src/a.ts \
  --lockfile-diff pnpm-lock.yaml
```

## How to develop

```bash
# Build:
cargo build -p soll-cli

# Run CLI tests:
cargo xtask verify --filter lockfile_cli

# Run all tests:
cargo xtask verify
```
