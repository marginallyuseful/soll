# filescope-cli

The `filescope` binary — FileScope's command-line interface.

## Why this crate exists

Provides the user-facing entry point for FileScope's affected-set computation. The `filescope affected` sub-command accepts changed source files and optional lockfile flags, then outputs the affected set as JSON.

## Architecture position

```
cli crate (filescope binary)
    │
    ├── filescope-graph   — AffectedSet::compute_with_deps
    ├── filescope-lockfile — parse → hash → diff pipeline
    └── filescope-core    — Vfs, FileId
```

## How to use

```bash
# Source-file-only affected set:
filescope affected --changed src/a.ts src/b.ts

# Include lockfile changes (explicit old/new):
filescope affected --changed src/a.ts \
  --lockfile-old pnpm-lock.yaml.bak \
  --lockfile-new pnpm-lock.yaml

# Diff lockfile against git HEAD:
filescope affected --changed src/a.ts \
  --lockfile-diff pnpm-lock.yaml
```

## How to develop

```bash
# Build:
cargo build -p filescope-cli

# Run CLI tests:
cargo xtask verify --filter lockfile_cli

# Run all tests:
cargo xtask verify
```
