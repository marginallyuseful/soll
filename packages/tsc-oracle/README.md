# @file-scopr/tsc-oracle

Ground-truth import graph builder using the TypeScript compiler API.

## Why this package exists

`tsc-oracle` builds the authoritative import graph for a TypeScript/TSX repository
by running `ts.resolveModuleName` from the TypeScript compiler API against every
source file. This ground truth is compared against filescope's computed graph to
detect missing or extra edges.

## Architecture

This package sits in the tool layer — it is invoked by `cargo xtask check-repo` as
a subprocess and communicates via JSON stdout. It is not part of the filescope
runtime; it is only used for development-time oracle comparisons.

## Usage

```bash
# Build the CLI
pnpm build

# Run against a repository
node dist/cli.js \
  --root /path/to/repo \
  --changed packages/effect/src/index.ts \
  [--exclude-prefix vendor/]
```

Output is JSON with shape `{ edges, affected, files }`.

## Development

```bash
# Install dependencies
pnpm install

# Run tests
pnpm test

# Type-check
pnpm typecheck

# Build
pnpm build
```
